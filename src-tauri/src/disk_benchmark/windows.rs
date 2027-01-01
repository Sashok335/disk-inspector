use super::{Benchmark, Options, Phase, Progress};
use std::{
    fs::{File, OpenOptions},
    io::{self, Read, Seek, Write},
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::{
    Foundation::{GENERIC_READ, GENERIC_WRITE},
    Storage::FileSystem::{
        FileStorageInfo, GetDriveTypeW, GetFileInformationByHandleEx, GetFinalPathNameByHandleW,
        DELETE, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_DELETE_ON_CLOSE, FILE_FLAG_NO_BUFFERING,
        FILE_FLAG_WRITE_THROUGH, FILE_NAME_OPENED, FILE_READ_ATTRIBUTES, FILE_STORAGE_INFO,
        VOLUME_NAME_GUID,
    },
};

const MIB: usize = 1024 * 1024;

const BLOCK_BYTES: usize = 4 * MIB;
const UPDATE_BYTES: usize = 16 * MIB;

fn drive_root(path: &str) -> Result<PathBuf, String> {
    match path.as_bytes() {
        [letter, b':', b'\\' | b'/'] if letter.is_ascii_alphabetic() => {
            let letter = letter.to_ascii_uppercase();
            let root = [u16::from(letter), u16::from(b':'), u16::from(b'\\'), 0];
            // DRIVE_REMOVABLE and DRIVE_FIXED.
            if matches!(unsafe { GetDriveTypeW(root.as_ptr()) }, 2 | 3) {
                return Ok(PathBuf::from(format!("{}:\\", char::from(letter))));
            }
            Err("Выбранный раздел больше недоступен для теста.".into())
        }
        _ => Err("Выбери локальный раздел Windows для теста.".into()),
    }
}

fn volume_id(file: &File) -> io::Result<String> {
    let flags = VOLUME_NAME_GUID | FILE_NAME_OPENED;
    let length =
        unsafe { GetFinalPathNameByHandleW(file.as_raw_handle(), std::ptr::null_mut(), 0, flags) };
    if length == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut buffer = vec![0; length as usize];
    let length = unsafe {
        GetFinalPathNameByHandleW(file.as_raw_handle(), buffer.as_mut_ptr(), length, flags)
    } as usize;
    if length == 0 || length >= buffer.len() {
        return Err(io::Error::last_os_error());
    }
    let path = String::from_utf16_lossy(&buffer[..length]);
    path.strip_prefix(r"\\?\")
        .and_then(|path| path.split('\\').next())
        .filter(|part| {
            part.get(..7)
                .is_some_and(|head| head.eq_ignore_ascii_case("volume{"))
                && part.ends_with('}')
        })
        .map(str::to_ascii_lowercase)
        .ok_or_else(|| io::Error::other("Windows не вернула идентификатор тома."))
}

fn directory_volume(path: &Path) -> io::Result<String> {
    let file = File::options()
        .access_mode(FILE_READ_ATTRIBUTES)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)?;
    if !file.metadata()?.is_dir() {
        return Err(io::Error::other("Выбранный путь должен быть папкой."));
    }
    volume_id(&file)
}

fn create_test_file(directory: &Path, volume: &str, mib: usize) -> Result<File, String> {
    if directory_volume(directory).as_deref().ok() != Some(volume) {
        return Err("Выбери доступную папку на том же разделе.".into());
    }
    let free = crate::platform::free_space(directory)
        .ok_or("Не удалось узнать свободное место в папке теста.")?;
    if free < ((mib + 256) * MIB) as u64 {
        return Err(format!(
            "Для теста нужно не меньше {} МиБ свободного места.",
            mib + 256
        ));
    }

    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let path = directory.join(format!(
        "disk-inspector-speed-{}-{nonce}.tmp",
        std::process::id()
    ));
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .access_mode(GENERIC_READ | GENERIC_WRITE | DELETE)
        .share_mode(0)
        .custom_flags(FILE_FLAG_NO_BUFFERING | FILE_FLAG_WRITE_THROUGH | FILE_FLAG_DELETE_ON_CLOSE)
        .open(path)
        .map_err(|error| format!("Не удалось создать временный файл теста. {error}"))?;

    // Check the open handle before writing, even if a junction changed during creation.
    if volume_id(&file).as_deref().ok() != Some(volume) {
        return Err("Папка теста теперь находится на другом разделе.".into());
    }
    Ok(file)
}

fn alignment(file: &File) -> io::Result<usize> {
    let mut info = FILE_STORAGE_INFO::default();
    let ok = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileStorageInfo,
            (&mut info as *mut FILE_STORAGE_INFO).cast(),
            std::mem::size_of::<FILE_STORAGE_INFO>() as u32,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    let logical = info.LogicalBytesPerSector as usize;
    let aligned = (info.PhysicalBytesPerSectorForAtomicity as usize)
        .max(info.PhysicalBytesPerSectorForPerformance as usize)
        .max(info.FileSystemEffectivePhysicalBytesPerSectorForAtomicity as usize)
        .max(logical);
    if logical == 0
        || BLOCK_BYTES % logical != 0
        || !aligned.is_power_of_two()
        || aligned > BLOCK_BYTES
    {
        return Err(io::Error::other(
            "Размер сектора не подходит для прямого доступа.",
        ));
    }
    Ok(aligned)
}

fn fill_block(block: &mut [u8]) {
    // Incompressible data avoids measuring a stream of zeroes on compressed storage.
    let mut value = 0xe94a_3f13_d2f1_7c9bu64;
    for chunk in block.chunks_exact_mut(8) {
        value ^= value << 13;
        value ^= value >> 7;
        value ^= value << 17;
        chunk.copy_from_slice(&value.to_le_bytes());
    }
}

fn transfer(
    file: &mut File,
    block: &mut [u8],
    phase: Phase,
    options: Options,
    pass: usize,
    cancelled: &AtomicBool,
    progress: &mut impl FnMut(Progress) -> bool,
) -> io::Result<Option<Duration>> {
    let bytes = options.size_mib * MIB;
    let count = bytes / block.len();
    let writing = matches!(phase, Phase::Writing);
    let order = options.random.then(|| {
        super::offsets(
            count,
            0x597c_7214_e155_cb83 ^ (pass * 2 + writing as usize) as u64,
        )
    });
    let mut time = Duration::ZERO;
    let mut last_time = time;
    let mut last = 0;
    file.rewind()?;
    for index in 0..count {
        if cancelled.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let position = order.as_ref().map_or(index, |v| v[index]) * block.len();
        if writing {
            for (page, chunk) in block.chunks_exact_mut(4096).enumerate() {
                let mark = (position + page * 4096 + pass * bytes) as u64;
                chunk[..8].copy_from_slice(&mark.to_le_bytes());
            }
        }
        let start = Instant::now();
        if options.random {
            file.seek(io::SeekFrom::Start(position as u64))?;
        }
        let actual = if writing {
            file.write(block)?
        } else {
            file.read(block)?
        };
        if actual != block.len() {
            return Err(io::Error::other("Устройство вернуло неполный блок данных."));
        }
        if writing && index + 1 == count {
            file.sync_all()?;
        }
        time += start.elapsed();
        let done = (index + 1) * block.len();
        if done == bytes
            || time - last_time >= Duration::from_millis(100)
            || (!options.random && done - last >= UPDATE_BYTES)
        {
            let speed = (done - last) as f64 / (time - last_time).as_secs_f64().max(1e-9) / 1e6;
            if !progress(Progress {
                phase: Some(phase),
                pass,
                speed,
                completed_bytes: ((2 * (pass - 1) + (!writing) as usize) * bytes + done) as u64,
                total_bytes: (2 * bytes * options.passes) as u64,
            }) {
                return Ok(None);
            }
            last_time = time;
            last = done;
        }
    }
    Ok(Some(time))
}

pub fn volume_key(drive: &str) -> Result<String, String> {
    let root = drive_root(drive)?;
    directory_volume(&root).map_err(|error| format!("Не удалось определить раздел. {error}"))
}

pub fn run(
    drive: &str,
    folder: Option<&Path>,
    app_data: &Path,
    options: Options,
    cancelled: &AtomicBool,
    mut progress: impl FnMut(Progress) -> bool,
) -> Result<Option<(String, Benchmark)>, String> {
    let root = drive_root(drive)?;
    if cancelled.load(Ordering::Relaxed) {
        return Ok(None);
    }
    let volume = directory_volume(&root)
        .map_err(|error| format!("Не удалось определить раздел. {error}"))?;
    if cancelled.load(Ordering::Relaxed) {
        return Ok(None);
    }

    let mut file = if let Some(folder) = folder {
        create_test_file(folder, &volume, options.size_mib)?
    } else {
        // A system drive often permits writes to the user profile but not to its root.
        let mut outcome = Err("Выбери папку на этом разделе для теста.".to_owned());
        for candidate in [&std::env::temp_dir(), app_data, &root] {
            if cancelled.load(Ordering::Relaxed) {
                return Ok(None);
            }
            outcome = create_test_file(candidate, &volume, options.size_mib);
            if outcome.is_ok() {
                break;
            }
        }
        outcome?
    };
    if cancelled.load(Ordering::Relaxed) {
        return Ok(None);
    }
    let aligned = alignment(&file)
        .map_err(|error| format!("Прямой доступ к файлу теста недоступен. {error}"))?;
    let mut buffer = vec![0; BLOCK_BYTES + aligned - 1];
    let offset = buffer.as_ptr().align_offset(aligned);
    let block = &mut buffer[offset..offset + BLOCK_BYTES];
    fill_block(block);

    let bytes = options.size_mib * MIB;
    let mut times = [Duration::ZERO; 2];
    if options.random {
        if aligned > 4096 {
            return Err("Накопитель не поддерживает выравнивание 4 КиБ.".into());
        }
        // Allocate and initialize the working set outside the timed random pass.
        for n in 0..bytes / BLOCK_BYTES {
            if cancelled.load(Ordering::Relaxed) {
                return Ok(None);
            }
            block[..8].copy_from_slice(&(n as u64).to_le_bytes());
            file.write_all(block).map_err(|e| e.to_string())?;
        }
        file.sync_all().map_err(|e| e.to_string())?;
    }
    let block = if options.random {
        &mut block[..4096]
    } else {
        block
    };
    for pass in 1..=options.passes {
        for (i, phase) in [Phase::Writing, Phase::Reading].into_iter().enumerate() {
            let Some(elapsed) = transfer(
                &mut file,
                block,
                phase,
                options,
                pass,
                cancelled,
                &mut progress,
            )
            .map_err(|e| format!("Ошибка теста накопителя. {e}"))?
            else {
                return Ok(None);
            };
            times[i] += elapsed;
        }
    }
    let rate =
        |elapsed: Duration| (bytes * options.passes) as f64 / elapsed.as_secs_f64().max(1e-9) / 1e6;
    Ok(Some((
        volume,
        Benchmark {
            bytes: bytes as u64,
            random: options.random,
            passes: options.passes,
            write_mb_per_second: rate(times[0]),
            read_mb_per_second: rate(times[1]),
        },
    )))
}
