use super::Usage;
use std::{
    ffi::OsString,
    fs::{File, OpenOptions},
    io,
    mem::{offset_of, size_of},
    os::windows::{fs::OpenOptionsExt, ffi::OsStringExt, io::AsRawHandle},
    path::Path,
    ptr,
};
use windows_sys::Win32::{
    Foundation::{GetLastError, ERROR_NO_MORE_FILES},
    Storage::FileSystem::{
        FileIdBothDirectoryInfo, GetFileInformationByHandle, GetFileInformationByHandleEx, GetVolumeInformationByHandleW,
        BY_HANDLE_FILE_INFORMATION,
        FILE_ATTRIBUTE_COMPRESSED, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_ENCRYPTED,
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_SPARSE_FILE, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_ID_BOTH_DIR_INFO, FILE_LIST_DIRECTORY,
        FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    },
};

pub struct NativeEntry {
    pub name: OsString,
    pub reference: u64,
    pub directory: bool,
    pub logical: u64,
    pub modified_ms: i64,
    pub offline: bool,
    pub usage: Option<Usage>,
    pub needs_metadata: bool,
}

pub(super) fn open_directory(path: &Path) -> Option<File> {
    OpenOptions::new().access_mode(FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES)
        .share_mode(FILE_SHARE_DELETE | FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path).ok()
}

// Works on removable FAT/exFAT volumes as well as NTFS.
pub fn root_id(path: &Path) -> Option<(u32, u32, u32)> {
    let file = open_directory(path)?;
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return None;
    }
    Some((info.dwVolumeSerialNumber, info.nFileIndexHigh, info.nFileIndexLow))
}

pub fn volume(path: &Path) -> Option<u32> {
    let directory = open_directory(path)?;
    let mut serial = 0;
    let mut filesystem = [0u16; 16];
    if unsafe { GetVolumeInformationByHandleW(directory.as_raw_handle(), ptr::null_mut(), 0, &mut serial,
        ptr::null_mut(), ptr::null_mut(), filesystem.as_mut_ptr(), filesystem.len() as u32) } == 0
        || !filesystem.iter().copied().take_while(|&ch| ch != 0).eq("NTFS".encode_utf16())
    {
        return None;
    }
    Some(serial)
}

pub struct Directory {
    handle: File,
    volume: u32,
    buffer: Vec<u64>,
    next_offset: Option<usize>,
    done: bool,
}

impl Directory {
    pub fn reference(&self) -> Option<u64> {
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        if unsafe { GetFileInformationByHandle(self.handle.as_raw_handle(), &mut info) } == 0
            || info.dwVolumeSerialNumber != self.volume || info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return None;
        }
        Some((u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow))
    }

    fn refill(&mut self) -> io::Result<()> {
        let byte_len = self.buffer.len() * size_of::<u64>();
        let found = unsafe { GetFileInformationByHandleEx(self.handle.as_raw_handle(), FileIdBothDirectoryInfo,
            self.buffer.as_mut_ptr().cast(), byte_len as u32) };
        if found != 0 {
            self.next_offset = Some(0);
            return Ok(());
        }
        self.done = true;
        let error = unsafe { GetLastError() };
        if error == ERROR_NO_MORE_FILES { Ok(()) } else { Err(io::Error::from_raw_os_error(error as i32)) }
    }

    fn record(&mut self, offset: usize) -> Option<Option<NativeEntry>> {
        let len = self.buffer.len() * size_of::<u64>();
        let data = unsafe { std::slice::from_raw_parts(self.buffer.as_ptr().cast::<u8>(), len) };
        let header = data.get(offset..offset + size_of::<FILE_ID_BOTH_DIR_INFO>())?;
        let record = unsafe { ptr::read_unaligned(header.as_ptr().cast::<FILE_ID_BOTH_DIR_INFO>()) };
        let start = offset + offset_of!(FILE_ID_BOTH_DIR_INFO, FileName);
        let end = start.checked_add(record.FileNameLength as usize)?;
        let name = data.get(start..end)?;
        if name.is_empty() || name.len() % 2 != 0 || start % 2 != 0 { return None; }
        // The buffer has u64 alignment, and each filename has an even offset and length.
        let name = unsafe { std::slice::from_raw_parts(name.as_ptr().cast::<u16>(), name.len() / 2) };
        self.next_offset = if record.NextEntryOffset == 0 { None } else {
            let next = offset.checked_add(record.NextEntryOffset as usize)?;
            if next < end || next <= offset || next >= len { return None; }
            Some(next)
        };
        if name == [46] || name == [46, 46] { return Some(None); }

        let attributes = record.FileAttributes;
        let directory = attributes & FILE_ATTRIBUTE_DIRECTORY != 0;
        let offline = super::offline_attributes(attributes);
        let special = FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_COMPRESSED | FILE_ATTRIBUTE_SPARSE_FILE | FILE_ATTRIBUTE_ENCRYPTED;
        let needs_metadata = attributes & special != 0
            || !directory && !offline && (record.AllocationSize < 0 || record.EndOfFile < 0 || record.FileId == 0);
        let usage = (!directory && !offline && !needs_metadata).then_some(Usage {
            bytes: record.AllocationSize as u64,
            identity: Some((self.volume.into(), record.FileId as u64 as u128)),
            estimated: false,
        });
        Some(Some(NativeEntry {
            name: OsString::from_wide(name), reference: record.FileId as u64, directory,
            modified_ms: record.LastWriteTime / 10_000 - 11_644_473_600_000,
            logical: record.EndOfFile.max(0) as u64, offline, usage, needs_metadata,
        }))
    }
}

impl Iterator for Directory {
    type Item = io::Result<NativeEntry>;

    fn next(&mut self) -> Option<Self::Item> {
        while !self.done {
            if self.next_offset.is_none() {
                if let Err(error) = self.refill() { return Some(Err(error)); }
            }
            let offset = self.next_offset?;
            match self.record(offset) {
                Some(Some(entry)) => return Some(Ok(entry)),
                Some(None) => continue,
                None => {
                    self.done = true;
                    return Some(Err(io::ErrorKind::InvalidData.into()));
                }
            }
        }
        None
    }
}

/// NTFS supplies names, file IDs and allocated sizes in a single directory enumeration.
pub fn read_directory(folder: &Path, volume: u32) -> Option<Directory> {
    let mut directory = Directory {
        handle: open_directory(folder)?, volume, buffer: vec![0u64; 4 * 1024], next_offset: None, done: false,
    };
    directory.refill().ok()?;
    Some(directory)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn ntfs_directory_allocations_match_handle_measurement() {
        let paths = std::env::temp_dir().join(format!("disk-inspector-ntfs-{}", std::process::id()));
        fs::create_dir_all(&paths).unwrap();
        let first = paths.join("first.bin");
        let link = paths.join("alias.bin");
        fs::write(&first, vec![7; 5_123]).unwrap();
        fs::hard_link(&first, &link).unwrap();
        for index in 0..18 {
            fs::write(paths.join(format!("file-{index}.bin")), vec![1; index * 71]).unwrap();
        }
        if let Some(volume) = volume(&paths) {
            let entries = read_directory(&paths, volume).unwrap().collect::<io::Result<Vec<_>>>().unwrap();
            assert_eq!(entries.len(), 20);
            let mut first_id = None;
            let mut alias_id = None;
            for entry in entries {
                let path = paths.join(&entry.name);
                let metadata = path.metadata().unwrap();
                let from_dir = entry.usage.unwrap();
                let from_handle = super::super::usage(&path, &metadata);
                assert_eq!(from_dir.bytes, from_handle.bytes);
                if entry.name == "first.bin" { first_id = from_dir.identity; }
                if entry.name == "alias.bin" { alias_id = from_dir.identity; }
            }
            assert!(first_id.is_some());
            assert_eq!(first_id, alias_id);
        }
        fs::remove_dir_all(paths).unwrap();
    }
}
