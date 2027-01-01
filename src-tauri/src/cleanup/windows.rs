use super::{Locker, Outcome, Prepared};
use crate::{model::Entry, platform};
use ::windows::{
    core::PCWSTR,
    Win32::{
        System::Com::{
            CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
            COINIT_APARTMENTTHREADED,
        },
        UI::Shell::{
            FileOperation, IFileOperation, IShellItem, SHCreateItemFromParsingName,
            FOFX_EARLYFAILURE, FOFX_RECYCLEONDELETE, FOF_ALLOWUNDO, FOF_NOERRORUI, FOF_SILENT,
            FOF_WANTNUKEWARNING,
        },
    },
};
use std::{
    ffi::OsStr,
    fs::{self, File, OpenOptions},
    io,
    mem::{size_of, zeroed},
    os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle},
    path::{Path, PathBuf},
    ptr,
    sync::atomic::{AtomicU64, Ordering},
};
use windows_sys::Win32::{
    Foundation::{
        CloseHandle, ERROR_LOCK_VIOLATION, ERROR_MORE_DATA, ERROR_SHARING_VIOLATION, FILETIME,
        HANDLE,
    },
    Security::{EqualSid, GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER},
    Storage::FileSystem::{
        GetDriveTypeW, GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
        FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    },
    System::{
        RemoteDesktop::ProcessIdToSessionId,
        RestartManager::{
            RmCritical, RmEndSession, RmExplorer, RmGetList, RmRegisterResources, RmService,
            RmStartSession, CCH_RM_SESSION_KEY, RM_PROCESS_INFO,
        },
        Threading::{
            GetCurrentProcess, GetProcessTimes, IsProcessCritical, OpenProcess, OpenProcessToken,
            QueryFullProcessImageNameW, TerminateProcess, WaitForSingleObject,
            PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
        },
    },
};

const DELETE_ACCESS: u32 = 0x0001_0000;
const SHARE_ALL: u32 = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
static NEXT_TOKEN: AtomicU64 = AtomicU64::new(1);

#[derive(PartialEq, Eq)]
struct FileIdentity {
    volume: u32,
    id: u64,
    created: u64,
    modified: u64,
    size: u64,
}

pub(super) struct Pending {
    pub token: String,
    pub reported_bytes: u64,
    source: PathBuf,
    path: PathBuf,
    identity: FileIdentity,
    offered: Vec<String>,
    pub guard: Option<crate::review::Guard>,
}

fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain([0]).collect()
}

fn parts(high: u32, low: u32) -> u64 {
    (u64::from(high) << 32) | u64::from(low)
}

fn time(value: FILETIME) -> u64 {
    parts(value.dwHighDateTime, value.dwLowDateTime)
}

fn open_file(path: &Path, access: u32) -> io::Result<File> {
    OpenOptions::new()
        .access_mode(access)
        .share_mode(SHARE_ALL)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

fn identity(path: &Path) -> Result<FileIdentity, String> {
    let file = open_file(path, 0).map_err(|error| format!("Файл недоступен: {error}"))?;
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { zeroed() };
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(format!(
            "Не удалось проверить файл: {}",
            io::Error::last_os_error()
        ));
    }
    if info.dwFileAttributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
        return Err("Для этой операции нужен обычный файл.".into());
    }
    let id = parts(info.nFileIndexHigh, info.nFileIndexLow);
    if id == 0 {
        return Err("Диск не вернул идентификатор файла. Открой его в Проводнике.".into());
    }
    Ok(FileIdentity {
        volume: info.dwVolumeSerialNumber,
        id,
        created: time(info.ftCreationTime),
        modified: time(info.ftLastWriteTime),
        size: parts(info.nFileSizeHigh, info.nFileSizeLow),
    })
}

fn is_windows_file(path: &str) -> bool {
    let system = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let root = system.trim_end_matches('\\').to_lowercase();
    let path = path.to_lowercase();
    path == root || path.starts_with(&format!("{root}\\"))
}

pub(crate) fn local_fixed(path: &str) -> bool {
    let bytes = path.as_bytes();
    if bytes.len() < 4 || !bytes[0].is_ascii_alphabetic() || &bytes[1..3] != b":\\" {
        return false;
    }
    let root = wide(OsStr::new(&path[..3]));
    unsafe { GetDriveTypeW(root.as_ptr()) == 3 }
}

enum Probe {
    Available,
    Locked,
}

fn probe(path: &Path) -> Result<Probe, String> {
    match open_file(path, DELETE_ACCESS) {
        Ok(_) => Ok(Probe::Available),
        Err(error) if matches!(error.raw_os_error(), Some(code) if code == ERROR_SHARING_VIOLATION as i32 || code == ERROR_LOCK_VIOLATION as i32) => {
            Ok(Probe::Locked)
        }
        Err(error) => Err(format!("Windows не разрешила переместить файл: {error}")),
    }
}

impl Pending {
    pub fn prepare(path: &Path) -> Result<(Self, Prepared), String> {
        // Test the scanned path before resolving its ancestors, so a replacement link is rejected.
        let original = identity(path)?;
        let source = path.to_owned();
        let path = fs::canonicalize(path).map_err(|error| error.to_string())?;
        if original != identity(&path)? {
            return Err("Файл изменился. Открой карточку снова.".into());
        }
        let display = platform::display_path(&path);
        if !local_fixed(&display) || is_windows_file(&display) {
            return Err("Эта папка обслуживается через Проводник Windows.".into());
        }
        let token = NEXT_TOKEN.fetch_add(1, Ordering::Relaxed).to_string();
        let prepared = Prepared {
            token: token.clone(),
            path: display,
            lockers: None,
        };
        Ok((
            Self {
                token,
                source,
                reported_bytes: original.size,
                path,
                identity: original,
                offered: Vec::new(),
                guard: None,
            },
            prepared,
        ))
    }

    pub(super) fn receipt(&self)->String { self.identity.receipt() }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn from_report(entry: &Entry) -> Result<(Self, Prepared), String> {
        let (mut file, prepared) = Self::prepare(Path::new(&entry.path))?;
        if prepared.path != entry.path {
            return Err("Путь файла изменился. Обнови отчёт перед очисткой.".into());
        }
        if file.identity.size != entry.logical_bytes {
            return Err("Размер файла изменился. Обнови отчёт перед очисткой.".into());
        }
        file.reported_bytes = entry.bytes;
        Ok((file, prepared))
    }

    fn verify(&self) -> Result<(), String> {
        if self.identity != identity(&self.path)? || self.identity != identity(&self.source)? {
            return Err("Файл изменился после подтверждения. Открой карточку снова.".into());
        }
        Ok(())
    }

    pub fn inspect(&mut self) -> Result<Prepared, String> {
        self.verify()?;
        let lockers = if matches!(probe(&self.path)?, Probe::Locked) {
            Some(self.read_lockers()?)
        } else {
            self.offered.clear();
            None
        };
        Ok(Prepared { token: self.token.clone(), path: platform::display_path(&self.path), lockers })
    }

    pub fn recycle(&mut self, selected: Option<&str>) -> Result<Outcome, String> {
        self.verify()?;
        if matches!(probe(&self.path)?, Probe::Locked) {
            let processes = lockers(&self.path)?;
            if let Some(selected) =
                selected.filter(|key| self.offered.iter().any(|offered| offered == key))
            {
                if let Some(process) = processes.iter().find(|process| process.key() == selected) {
                    if !process.may_stop() {
                        return Err("Windows не разрешает завершить выбранный процесс.".into());
                    }
                    self.verify()?;
                    process.stop()?;
                }
            }
            if matches!(probe(&self.path)?, Probe::Locked) {
                return self.conflict();
            }
        }
        self.verify()?;
        // Keep the retained copy open without write/delete sharing through the move.
        let _keeper = self.guard.as_ref().map(|guard| guard.verify()).transpose()?;
        self.verify()?;
        match recycle_item(&self.path) {
            Ok(()) => Ok(Outcome::Recycled),
            Err(error) => match probe(&self.path) {
                Ok(Probe::Locked) => self.conflict(),
                _ => Err(error),
            },
        }
    }

    fn conflict(&mut self) -> Result<Outcome, String> {
        Ok(Outcome::Locked { lockers: self.read_lockers()? })
    }

    fn read_lockers(&mut self) -> Result<Vec<Locker>, String> {
        let lockers: Vec<_> = lockers(&self.path)?
            .into_iter()
            .map(|process| {
                let can_stop = process.may_stop() && process.handle().is_some();
                Locker {
                    key: process.key(),
                    pid: process.info.Process.dwProcessId,
                    name: process.name(),
                    can_stop,
                }
            })
            .collect();
        self.offered = lockers
            .iter()
            .filter(|locker| locker.can_stop)
            .map(|locker| locker.key.clone())
            .collect();
        Ok(lockers)
    }
}

struct RestartSession(u32);

impl Drop for RestartSession {
    fn drop(&mut self) {
        unsafe {
            RmEndSession(self.0);
        }
    }
}

fn lockers(path: &Path) -> Result<Vec<LockProcess>, String> {
    let mut handle = 0;
    let mut key = [0u16; CCH_RM_SESSION_KEY as usize + 1];
    let status = unsafe { RmStartSession(&mut handle, 0, key.as_mut_ptr()) };
    if status != 0 {
        return Err(format!(
            "Не удалось определить процессы Windows (код {status})."
        ));
    }
    let session = RestartSession(handle);
    let path = platform::display_path(path);
    let path = wide(OsStr::new(&path));
    let resources = [path.as_ptr()];
    let status = unsafe {
        RmRegisterResources(
            session.0,
            1,
            resources.as_ptr(),
            0,
            ptr::null(),
            0,
            ptr::null(),
        )
    };
    if status != 0 {
        return Err(format!(
            "Windows не вернула сведения о файле (код {status})."
        ));
    }
    let mut needed = 0u32;
    let mut reboot = 0u32;
    let mut rows = Vec::<RM_PROCESS_INFO>::new();
    for _ in 0..5 {
        let mut count = rows.len() as u32;
        let output = if rows.is_empty() {
            ptr::null_mut()
        } else {
            rows.as_mut_ptr()
        };
        let result = unsafe { RmGetList(session.0, &mut needed, &mut count, output, &mut reboot) };
        if result == 0 {
            rows.truncate(count as usize);
            return Ok(rows.into_iter().map(|info| LockProcess { info }).collect());
        }
        if result != ERROR_MORE_DATA || needed > 32768 {
            return Err(format!(
                "Не удалось получить список процессов Windows (код {result})."
            ));
        }
        rows.resize_with(needed as usize, || unsafe { zeroed() });
    }
    Err("Список процессов меняется. Повтори попытку.".into())
}

struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

struct LockProcess {
    info: RM_PROCESS_INFO,
}

impl LockProcess {
    fn key(&self) -> String {
        format!(
            "{}:{}",
            self.info.Process.dwProcessId,
            time(self.info.Process.ProcessStartTime)
        )
    }

    fn name(&self) -> String {
        let text = &self.info.strAppName;
        let length = text
            .iter()
            .position(|&value| value == 0)
            .unwrap_or(text.len());
        if length == 0 {
            format!("Процесс {}", self.info.Process.dwProcessId)
        } else {
            String::from_utf16_lossy(&text[..length])
        }
    }

    fn may_stop(&self) -> bool {
        let pid = self.info.Process.dwProcessId;
        if pid == 0
            || pid == std::process::id()
            || [RmCritical, RmExplorer, RmService].contains(&self.info.ApplicationType)
        {
            return false;
        }
        let mut own_session = 0;
        unsafe {
            ProcessIdToSessionId(std::process::id(), &mut own_session) != 0
                && own_session != 0
                && own_session == self.info.TSSessionId
        }
    }

    fn handle(&self) -> Option<Handle> {
        if !self.may_stop() {
            return None;
        }
        let raw = unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE | PROCESS_SYNCHRONIZE,
                0,
                self.info.Process.dwProcessId,
            )
        };
        if raw.is_null() {
            return None;
        }
        let handle = Handle(raw);
        let (mut created, mut exit, mut kernel, mut user) =
            unsafe { (zeroed(), zeroed(), zeroed(), zeroed()) };
        let mut critical = 0;
        let mut image = vec![0u16; 32768];
        let mut image_len = image.len() as u32;
        let inspected = unsafe {
            GetProcessTimes(raw, &mut created, &mut exit, &mut kernel, &mut user) != 0
                && IsProcessCritical(raw, &mut critical) != 0
                && QueryFullProcessImageNameW(raw, 0, image.as_mut_ptr(), &mut image_len) != 0
        };
        if !inspected
            || critical != 0
            || time(created) != time(self.info.Process.ProcessStartTime)
            || is_windows_file(&String::from_utf16_lossy(&image[..image_len as usize]))
            || !same_user(raw)
        {
            return None;
        }
        Some(handle)
    }

    fn stop(&self) -> Result<(), String> {
        let handle = self
            .handle()
            .ok_or("Процесс изменился или недоступен для завершения.")?;
        if unsafe { TerminateProcess(handle.0, 1) } == 0 {
            return Err(format!(
                "Не удалось завершить процесс: {}",
                io::Error::last_os_error()
            ));
        }
        if unsafe { WaitForSingleObject(handle.0, 5000) } != 0 {
            return Err(
                "Windows ещё завершает процесс. Повтори попытку через несколько секунд.".into(),
            );
        }
        Ok(())
    }
}

fn user_token(process: HANDLE) -> Option<Vec<usize>> {
    let mut raw = ptr::null_mut();
    if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut raw) } == 0 {
        return None;
    }
    let token = Handle(raw);
    let mut length = 0;
    unsafe {
        GetTokenInformation(token.0, TokenUser, ptr::null_mut(), 0, &mut length);
    }
    if (length as usize) < size_of::<TOKEN_USER>() || length > 65536 {
        return None;
    }
    let mut buffer = vec![0usize; (length as usize).div_ceil(size_of::<usize>())];
    let loaded = unsafe {
        GetTokenInformation(
            token.0,
            TokenUser,
            buffer.as_mut_ptr().cast(),
            length,
            &mut length,
        )
    };
    (loaded != 0).then_some(buffer)
}

fn same_user(process: HANDLE) -> bool {
    let Some(own) = user_token(unsafe { GetCurrentProcess() }) else {
        return false;
    };
    let Some(other) = user_token(process) else {
        return false;
    };
    unsafe {
        let own = &*own.as_ptr().cast::<TOKEN_USER>();
        let other = &*other.as_ptr().cast::<TOKEN_USER>();
        EqualSid(own.User.Sid, other.User.Sid) != 0
    }
}

struct Apartment;

impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe {
            CoUninitialize();
        }
    }
}

impl FileIdentity {
    fn receipt(&self) -> String {
        format!("{}:{}:{}:{}:{}", self.volume, self.id, self.created, self.modified, self.size)
    }
}

pub(super) fn restore(database:&Path,id:i64)->Result<(),String>{
    let mut db=crate::store::connect(database).map_err(|e|e.to_string())?;
    let tx=db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|e|e.to_string())?;
    let (path,bytes,expected):(String,u64,String)=tx.query_row(
        "SELECT path,bytes,identity FROM cleanup_journal JOIN recycle_receipts ON journal_id=id
        WHERE id=?1 AND status='recycled' AND restored_at IS NULL",[id],
        |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).map_err(|_|"У этой записи нет подтверждения для восстановления.")?;
    let target=Path::new(&path);
    let parent=target.parent().ok_or("Недоступен исходный путь.")?;
    if !local_fixed(&path) || is_windows_file(&path)
        || !fs::canonicalize(parent).is_ok_and(|p|platform::display_path(&p).eq_ignore_ascii_case(&platform::display_path(parent)))
        || !fs::symlink_metadata(target).is_err_and(|e|e.kind()==io::ErrorKind::NotFound) {
        return Err("Исходная папка недоступна, изменилась или имя уже занято. Проверь Корзину Windows.".into());
    }
    let script=include_str!("restore.ps1");
    let list=platform::powershell(script).env("DI_RESTORE_DEST",&path).env_remove("DI_RESTORE_SOURCE")
        .output().map_err(|e|e.to_string())?;
    let candidates:Vec<String>=serde_json::from_slice(&list.stdout).map_err(|_|"Не удалось прочитать Корзину Windows.")?;
    let same=|p:&Path|identity(p).is_ok_and(|v|v.receipt()==expected);
    let mut exact=candidates.iter().filter(|p|local_fixed(p) && same(Path::new(p)));
    let item=exact.next().ok_or("Исходный файл не найден в Корзине или изменился.")?;
    if exact.next().is_some(){return Err("В Корзине несколько совпадений. Восстанови файл через Проводник.".into());}
    let status=platform::powershell(script).env("DI_RESTORE_DEST",&path).env("DI_RESTORE_SOURCE",item)
        .status().map_err(|e|e.to_string())?;
    if !status.success() || !same(target){return Err("Windows не подтвердила восстановление. Проверь исходную папку.".into());}
    tx.execute_batch(&format!("UPDATE recycle_receipts SET restored_at=strftime('%s','now')*1000 WHERE journal_id={id};
        UPDATE cleanup_journal SET detail='Восстановлен из Корзины' WHERE id={id};")).map_err(|e|e.to_string())?;
    let new_id=crate::cleanup_state::begin(&tx,&path,bytes).map_err(|e|e.to_string())?;
    crate::cleanup_state::finish(&tx,new_id,"restored",None).map_err(|e|e.to_string())?;
    tx.commit().map_err(|e|e.to_string())
}

#[cfg(test)]
#[test]
fn restores_exact_file_and_never_overwrites() {
    let Some(base)=std::env::var_os("DISK_INSPECTOR_LOCK_TEST_ROOT") else{return;};
    let root=Path::new(&base).join("di-restore");
    fs::create_dir_all(&root).unwrap();
    let file=root.join("файл с пробелами.txt");
    let db=Path::new(&base).join("restore.sqlite3");
    crate::cleanup_state::initialize(&db).unwrap();
    fs::write(&file,b"take me back").unwrap();
    let cleanup=super::Cleanup::new(db.clone());
    let (mut pending,_)=Pending::prepare(&file).unwrap();
    assert!(matches!(cleanup.recycle_logged(&mut pending,None).unwrap(),Outcome::Recycled));
    fs::write(&file,b"another file").unwrap();
    assert!(cleanup.restore(1).is_err());
    assert_eq!(fs::read(&file).unwrap(),b"another file");
    fs::remove_file(&file).unwrap();
    cleanup.restore(1).unwrap();
    assert_eq!(fs::read(&file).unwrap(),b"take me back");
    assert!(cleanup.restore(1).is_err());
    assert_eq!(crate::cleanup_state::journal(&db,None).unwrap().len(),2);
}


fn recycle_item(path: &Path) -> Result<(), String> {
    // Shell file operations run in an STA. Join synchronously inside the Tauri blocking task.
    let path = path.to_owned();
    std::thread::spawn(move || {
        let shell = || -> ::windows::core::Result<bool> {
            unsafe {
                CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
                let _apartment = Apartment;
                let display = platform::display_path(&path);
                let text = wide(OsStr::new(&display));
                let item: IShellItem = SHCreateItemFromParsingName(PCWSTR(text.as_ptr()), None)?;
                let operation: IFileOperation =
                    CoCreateInstance(&FileOperation, None, CLSCTX_INPROC_SERVER)?;
                operation.SetOperationFlags(
                    FOF_ALLOWUNDO
                        | FOF_SILENT
                        | FOF_NOERRORUI
                        | FOF_WANTNUKEWARNING
                        | FOFX_EARLYFAILURE
                        | FOFX_RECYCLEONDELETE,
                )?;
                operation.DeleteItem(&item, None)?;
                let result = operation.PerformOperations();
                let aborted = operation.GetAnyOperationsAborted();
                result?;
                Ok(!aborted?.as_bool())
            }
        };
        match shell() {
            Ok(true)
                if fs::symlink_metadata(&path)
                    .is_err_and(|error| error.kind() == io::ErrorKind::NotFound) =>
            {
                Ok(())
            }
            Ok(_) => Err("Windows не переместила файл в Корзину.".into()),
            Err(error) => Err(format!("Корзина Windows вернула ошибку: {error}")),
        }
    })
    .join()
    .map_err(|_| "Не удалось выполнить операцию Корзины.")?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        process::{Child, Command, Stdio},
        time::{Duration, Instant},
    };

    struct TestChild(Child);

    impl Drop for TestChild {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    #[test]
    fn lock_holder_fixture() {
        let Some(path) = std::env::var_os("DISK_INSPECTOR_TEST_HELD_FILE") else {
            return;
        };
        let path = PathBuf::from(path);
        let _held = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .open(&path)
            .unwrap();
        fs::write(path.with_extension("ready"), []).unwrap();
        std::thread::sleep(Duration::from_secs(30));
    }

    #[test]
    #[ignore = "changes the Windows Recycle Bin; run with an isolated QA fixture"]
    fn recycle_waits_for_explicit_choice_of_the_holding_process() {
        let base = std::env::var_os("DISK_INSPECTOR_LOCK_TEST_ROOT")
            .map(PathBuf::from)
            .expect("set DISK_INSPECTOR_LOCK_TEST_ROOT to a disposable directory");
        let root = base.join(format!("DiskInspector-lock-test-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let path = root.join("DiskInspector-QA-locked.txt");
        fs::write(&path, "temporary fixture").unwrap();
        let child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "cleanup::windows::tests::lock_holder_fixture"])
            .env("DISK_INSPECTOR_TEST_HELD_FILE", &path)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut child = TestChild(child);
        let deadline = Instant::now() + Duration::from_secs(8);
        while !path.with_extension("ready").exists() {
            assert!(
                Instant::now() < deadline,
                "test child did not open the fixture"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(matches!(probe(&path).unwrap(), Probe::Locked));
        let (mut pending, _) = Pending::prepare(&path).unwrap();
        let Outcome::Locked { lockers } = pending.recycle(None).unwrap() else {
            panic!("file was not reported locked");
        };
        let locker = lockers
            .iter()
            .find(|locker| locker.pid == child.0.id())
            .expect("Restart Manager did not return the test child");
        assert!(locker.can_stop);
        assert!(child.0.try_wait().unwrap().is_none());
        assert!(matches!(
            pending.recycle(Some("invalid")).unwrap(),
            Outcome::Locked { .. }
        ));
        assert!(child.0.try_wait().unwrap().is_none());
        assert!(matches!(
            pending.recycle(Some(&locker.key)).unwrap(),
            Outcome::Recycled
        ));
        assert!(child.0.wait().unwrap().code() == Some(1));
        assert!(!path.exists());
        // The guest QA harness restores only the known fixture from the Recycle Bin before cleanup.
    }
}
