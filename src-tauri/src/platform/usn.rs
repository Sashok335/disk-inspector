use crate::platform::{self, Usage};
use std::{
    collections::HashSet,
    ffi::OsString,
    fs::{File, OpenOptions},
    mem::size_of,
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        fs::OpenOptionsExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::{Path, PathBuf},
    ptr,
    sync::atomic::{AtomicBool, Ordering},
};
use windows_sys::Win32::{
    Foundation::{GENERIC_READ, HANDLE},
    Security::{GetTokenInformation, IsTokenRestricted, TokenElevation, TokenStatistics, TOKEN_ELEVATION, TOKEN_QUERY, TOKEN_STATISTICS},
    Storage::FileSystem::{
        FileStandardInfo, GetFileInformationByHandle, GetFileInformationByHandleEx,
        GetVolumeNameForVolumeMountPointW, GetVolumePathNameW, BY_HANDLE_FILE_INFORMATION,
        FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_READ_ATTRIBUTES, FILE_READ_DATA, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
        FILE_STANDARD_INFO,
    },
    System::{
        IO::DeviceIoControl,
        Ioctl::{
            FSCTL_QUERY_USN_JOURNAL, FSCTL_READ_USN_JOURNAL, READ_USN_JOURNAL_DATA_V0,
            USN_JOURNAL_DATA_V0, USN_JOURNAL_DATA_V2,
        },
        Threading::{GetCurrentProcess, OpenProcessToken},
    },
};

pub const CLOSE: u32 = 0x8000_0000;
pub const HARD_LINK_CHANGE: u32 = 0x0001_0000;
const FILE_CREATE: u32 = 0x0000_0100;
const FILE_DELETE: u32 = 0x0000_0200;
const SECURITY_CHANGE: u32 = 0x0000_0800;
const RENAME: u32 = 0x0000_1000 | 0x0000_2000;
const REPARSE_POINT_CHANGE: u32 = 0x0010_0000;
pub const DIRECTORY_TREE_CHANGE: u32 = FILE_CREATE | FILE_DELETE | SECURITY_CHANGE | RENAME | REPARSE_POINT_CHANGE;

const SHARE_ALL: u32 = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
const MAX_JOURNAL_BYTES: usize = 32 * 1024 * 1024;
const READ_SIZE: usize = 64 * 1024;

#[derive(Clone, Copy)]
pub struct Cursor {
    pub journal_id: u64,
    pub first: i64,
    pub next: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Change {
    pub file: u64,
    pub parent: u64,
    pub reason: u32,
    usn: i64,
}

pub struct Journal {
    handle: File,
    pub volume: String,
    pub serial: u32,
    pub root: u64,
    pub ancestors: HashSet<u64>,
    pub session: String,
}

impl Journal {
    pub fn open(root: &Path, serial: u32) -> Option<Self> {
        let session = security_context()?;
        let (mount, volume) = volume_name(root)?;
        let handle = OpenOptions::new().access_mode(GENERIC_READ).share_mode(SHARE_ALL).open(&volume).ok()?;
        let root_ref = directory_ref(root, serial)?;
        let mut ancestors = HashSet::new();
        let mount = platform::display_path(&mount).trim_end_matches('\\').to_lowercase();
        for parent in root.ancestors().skip(1) {
            ancestors.insert(directory_ref(parent, serial)?);
            if platform::display_path(parent).trim_end_matches('\\').to_lowercase() == mount { break; }
        }
        Some(Self { handle, volume, serial, root: root_ref, ancestors, session })
    }

    pub fn cursor(&self) -> Option<Cursor> {
        let mut data = USN_JOURNAL_DATA_V2::default();
        let mut read = 0;
        if unsafe { DeviceIoControl(self.handle.as_raw_handle(), FSCTL_QUERY_USN_JOURNAL,
            ptr::null(), 0, (&mut data as *mut USN_JOURNAL_DATA_V2).cast(), size_of::<USN_JOURNAL_DATA_V2>() as u32,
            &mut read, ptr::null_mut()) } == 0 || (read as usize) < size_of::<USN_JOURNAL_DATA_V0>() {
            return None;
        }
        let first = data.FirstUsn.max(data.LowestValidUsn);
        (first >= 0 && data.NextUsn >= first).then_some(Cursor { journal_id: data.UsnJournalID, first, next: data.NextUsn })
    }

    pub fn changes(&self, from: i64, to: Cursor, cancelled: &AtomicBool,
        mut change: impl FnMut(Change) -> bool) -> Option<()> {
        if from < to.first || from > to.next || to.next - from > MAX_JOURNAL_BYTES as i64 {
            return None;
        }
        let mut input = READ_USN_JOURNAL_DATA_V0 {
            StartUsn: from, ReasonMask: u32::MAX, ReturnOnlyOnClose: 0,
            Timeout: 0, BytesToWaitFor: 0, UsnJournalID: to.journal_id,
        };
        let mut buffer = vec![0u8; READ_SIZE];
        let mut total = 0;
        while input.StartUsn < to.next {
            if cancelled.load(Ordering::Relaxed) { return None; }
            let mut size = 0;
            if unsafe { DeviceIoControl(self.handle.as_raw_handle(), FSCTL_READ_USN_JOURNAL,
                (&input as *const READ_USN_JOURNAL_DATA_V0).cast(), size_of::<READ_USN_JOURNAL_DATA_V0>() as u32,
                buffer.as_mut_ptr().cast(), buffer.len() as u32, &mut size, ptr::null_mut()) } == 0 {
                return None;
            }
            total += size as usize;
            if total > MAX_JOURNAL_BYTES { return None; }
            input.StartUsn = parse_batch(buffer.get(..size as usize)?, input.StartUsn, to.next, &mut change)?;
        }
        Some(())
    }
}

fn parse_batch(data: &[u8], from: i64, until: i64, visit: &mut impl FnMut(Change) -> bool) -> Option<i64> {
    let next = i64::from_le_bytes(data.get(..8)?.try_into().ok()?);
    if next <= from { return None; }
    let mut records = data.get(8..)?;
    let mut previous = from.checked_sub(1)?;
    while !records.is_empty() {
        let length = u32::from_le_bytes(records.get(..4)?.try_into().ok()?) as usize;
        let version = u16::from_le_bytes(records.get(4..6)?.try_into().ok()?);
        if version != 2 || length < 60 || length % 8 != 0 { return None; }
        let (record, rest) = records.split_at_checked(length)?;
        let change = Change {
            file: u64::from_le_bytes(record[8..16].try_into().ok()?),
            parent: u64::from_le_bytes(record[16..24].try_into().ok()?),
            usn: i64::from_le_bytes(record[24..32].try_into().ok()?),
            reason: u32::from_le_bytes(record[40..44].try_into().ok()?),
        };
        if change.usn <= previous || change.usn >= next { return None; }
        if change.usn >= until { break; }
        if !visit(change) { return None; }
        previous = change.usn;
        records = rest;
    }
    Some(next)
}

/// The volume driver can decline this request, in which case we keep normal speed.
pub fn seek_penalty(root: &Path) -> Option<bool> {
    use windows_sys::Win32::System::Ioctl::{
        PropertyStandardQuery, StorageDeviceSeekPenaltyProperty, DEVICE_SEEK_PENALTY_DESCRIPTOR,
        IOCTL_STORAGE_QUERY_PROPERTY, STORAGE_PROPERTY_QUERY,
    };
    let (_, volume) = volume_name(root)?;
    let handle = OpenOptions::new().access_mode(0).share_mode(SHARE_ALL).open(volume).ok()?;
    let query = STORAGE_PROPERTY_QUERY {
        PropertyId: StorageDeviceSeekPenaltyProperty,
        QueryType: PropertyStandardQuery,
        AdditionalParameters: [0],
    };
    let mut result = [0u8; size_of::<DEVICE_SEEK_PENALTY_DESCRIPTOR>()];
    let mut returned = 0;
    // Both buffers live until this synchronous request returns. Read the
    // BOOLEAN as a byte so even a malformed driver response is safe.
    let ok = unsafe {
        DeviceIoControl(handle.as_raw_handle(), IOCTL_STORAGE_QUERY_PROPERTY,
            ptr::from_ref(&query).cast(), size_of::<STORAGE_PROPERTY_QUERY>() as u32,
            result.as_mut_ptr().cast(), result.len() as u32, &mut returned, ptr::null_mut())
    };
    let offset = std::mem::offset_of!(DEVICE_SEEK_PENALTY_DESCRIPTOR, IncursSeekPenalty);
    (ok != 0 && returned as usize > offset).then(|| result[offset] != 0)
}

fn volume_name(root: &Path) -> Option<(PathBuf, String)> {
    let wide: Vec<_> = root.as_os_str().encode_wide().chain([0]).collect();
    let mut mount = vec![0u16; 32_768];
    if unsafe { GetVolumePathNameW(wide.as_ptr(), mount.as_mut_ptr(), mount.len() as u32) } == 0 { return None; }
    let mut volume = [0u16; 64];
    if unsafe { GetVolumeNameForVolumeMountPointW(mount.as_ptr(), volume.as_mut_ptr(), volume.len() as u32) } == 0 { return None; }
    let mount = PathBuf::from(OsString::from_wide(&mount[..mount.iter().position(|&unit| unit == 0)?]));
    let volume = String::from_utf16(&volume[..volume.iter().position(|&unit| unit == 0)?]).ok()?;
    Some((mount, volume.strip_suffix('\\')?.to_owned()))
}

pub fn directory_ref(path: &Path, serial: u32) -> Option<u64> {
    let file = super::ntfs::open_directory(path)?;
    let info = handle_info(&file)?;
    if info.dwVolumeSerialNumber != serial || info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
        || info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY == 0 { return None; }
    Some(reference(&info))
}

pub fn probe_file(path: &Path, serial: u32, original: &Usage, verify: bool) -> Option<(u64, Usage, bool)> {
    // Attribute-only opens do not participate in share checks. An exclusive data open
    // confirms there are no existing data handles or writable mappings without reading contents.
    let exclusive = if verify {
        OpenOptions::new().access_mode(FILE_READ_DATA | FILE_READ_ATTRIBUTES)
            .share_mode(0).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).open(path).ok()
    } else { None };
    let protected = exclusive.is_some();
    // NTFS directory entries can lag behind the current end-of-file of an open writer.
    let file = match exclusive {
        Some(file) => file,
        None => OpenOptions::new().access_mode(0).share_mode(SHARE_ALL)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).open(path).ok()?,
    };
    let info = handle_info(&file)?;
    if info.dwVolumeSerialNumber != serial || info.dwFileAttributes & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DIRECTORY) != 0
        || platform::offline_attributes(info.dwFileAttributes) {
        return None;
    }
    let mut standard = FILE_STANDARD_INFO::default();
    if unsafe { GetFileInformationByHandleEx(file.as_raw_handle(), FileStandardInfo,
        (&mut standard as *mut FILE_STANDARD_INFO).cast(), size_of::<FILE_STANDARD_INFO>() as u32) } == 0
        || standard.DeletePending { return None; }
    let identity = (u64::from(serial), u128::from(reference(&info)));
    let safe = protected && standard.NumberOfLinks == 1 && original.identity.is_none_or(|old| old == identity);
    Some((u64::try_from(standard.EndOfFile).ok()?, Usage {
        bytes: u64::try_from(standard.AllocationSize).ok()?,
        identity: Some(identity),
        estimated: false,
    }, safe))
}

fn handle_info(file: &File) -> Option<BY_HANDLE_FILE_INFORMATION> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    (unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } != 0).then_some(info)
}

fn reference(info: &BY_HANDLE_FILE_INFORMATION) -> u64 {
    (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow)
}

fn security_context() -> Option<String> {
    let mut raw: HANDLE = ptr::null_mut();
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut raw) } == 0 { return None; }
    let token = unsafe { OwnedHandle::from_raw_handle(raw) };
    if unsafe { IsTokenRestricted(token.as_raw_handle()) } != 0 { return None; }
    let mut info = TOKEN_STATISTICS::default();
    let mut elevation = TOKEN_ELEVATION::default();
    let mut size = 0;
    if unsafe { GetTokenInformation(token.as_raw_handle(), TokenStatistics, (&mut info as *mut TOKEN_STATISTICS).cast(),
        size_of::<TOKEN_STATISTICS>() as u32, &mut size) } == 0
        || unsafe { GetTokenInformation(token.as_raw_handle(), TokenElevation, (&mut elevation as *mut TOKEN_ELEVATION).cast(),
            size_of::<TOKEN_ELEVATION>() as u32, &mut size) } == 0 { return None; }
    Some(format!("{}:{}:{}:{}:{}", info.AuthenticationId.HighPart, info.AuthenticationId.LowPart,
        info.ModifiedId.HighPart, info.ModifiedId.LowPart, elevation.TokenIsElevated))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_usn_batch_and_ignores_records_after_cutoff() {
        let mut data = vec![0u8; 8 + 2 * 64];
        data[..8].copy_from_slice(&228i64.to_le_bytes());
        for (start, usn) in [(8, 100i64), (72, 164i64)] {
            data[start..start + 4].copy_from_slice(&64u32.to_le_bytes());
            data[start + 4..start + 6].copy_from_slice(&2u16.to_le_bytes());
            data[start + 8..start + 16].copy_from_slice(&9u64.to_le_bytes());
            data[start + 16..start + 24].copy_from_slice(&2u64.to_le_bytes());
            data[start + 24..start + 32].copy_from_slice(&usn.to_le_bytes());
            data[start + 40..start + 44].copy_from_slice(&CLOSE.to_le_bytes());
        }
        let mut changes = Vec::new();
        assert_eq!(parse_batch(&data, 100, 164, &mut |value| { changes.push(value); true }), Some(228));
        assert_eq!(changes, [Change { file: 9, parent: 2, reason: CLOSE, usn: 100 }]);
        assert_eq!(parse_batch(&data[..50], 100, 228, &mut |_| true), None);
        data[8 + 4] = 3;
        assert_eq!(parse_batch(&data, 100, 228, &mut |_| true), None);
    }
}
