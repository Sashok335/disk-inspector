use super::Usage;
use std::{
    collections::HashMap,
    ffi::{OsStr, OsString},
    fs::{Metadata, OpenOptions},
    mem::{offset_of, size_of},
    os::windows::{fs::{MetadataExt, OpenOptionsExt}, ffi::OsStringExt, io::AsRawHandle},
    path::Path,
    ptr,
};
use windows_sys::Win32::{
    Foundation::{GetLastError, ERROR_NO_MORE_FILES},
    Storage::FileSystem::{
        FileIdBothDirectoryInfo, GetFileInformationByHandleEx, GetVolumeInformationByHandleW,
        FILE_ATTRIBUTE_COMPRESSED, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_ENCRYPTED,
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_SPARSE_FILE, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_ID_BOTH_DIR_INFO, FILE_LIST_DIRECTORY,
        FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    },
};

const MAX_BATCH_FILES: usize = 32_768;

struct Allocation {
    bytes: u64,
    length: u64,
    attributes: u32,
    created: u64,
    modified: u64,
    file_id: u64,
}

// A wide NTFS directory can provide allocations and file IDs in batches. Small folders
// keep the ordinary per-file lookup, which is cheaper than an extra directory enumeration.
#[derive(Default)]
pub struct DirectoryUsage {
    visited: usize,
    volume: u32,
    entries: HashMap<OsString, Allocation>,
}

impl DirectoryUsage {
    pub fn file(&mut self, folder: &Path, name: &OsStr, metadata: &Metadata) -> Option<Usage> {
        self.visited += 1;
        if self.visited == 9 {
            if let Some((volume, entries)) = read_allocations(folder) {
                self.volume = volume;
                self.entries = entries;
            }
        }
        let entry = self.entries.remove(name)?;
        if entry.length != metadata.len() || entry.attributes != metadata.file_attributes()
            || entry.created != metadata.creation_time() || entry.modified != metadata.last_write_time()
        {
            return None;
        }
        Some(Usage {
            bytes: entry.bytes,
            identity: Some((self.volume.into(), entry.file_id.into())),
            estimated: false,
        })
    }
}

fn read_allocations(folder: &Path) -> Option<(u32, HashMap<OsString, Allocation>)> {
    let handle = OpenOptions::new().access_mode(FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(folder).ok()?;
    let raw = handle.as_raw_handle();
    let mut volume = 0;
    let mut filesystem = [0u16; 16];
    if unsafe { GetVolumeInformationByHandleW(raw, ptr::null_mut(), 0, &mut volume,
        ptr::null_mut(), ptr::null_mut(), filesystem.as_mut_ptr(), filesystem.len() as u32) } == 0
        || !filesystem.iter().copied().take_while(|&ch| ch != 0).eq("NTFS".encode_utf16())
    {
        return None;
    }

    let mut entries = HashMap::new();
    let mut buffer = vec![0u64; 8 * 1024];
    let byte_len = buffer.len() * size_of::<u64>();
    loop {
        let found = unsafe { GetFileInformationByHandleEx(raw, FileIdBothDirectoryInfo,
            buffer.as_mut_ptr().cast(), byte_len as u32) };
        if found == 0 {
            return (unsafe { GetLastError() } == ERROR_NO_MORE_FILES).then_some((volume, entries));
        }
        // The aligned buffer is initialized. Validate record and filename bounds before reading.
        let data = unsafe { std::slice::from_raw_parts(buffer.as_ptr().cast::<u8>(), byte_len) };
        let mut offset = 0usize;
        loop {
            let header = data.get(offset..offset + size_of::<FILE_ID_BOTH_DIR_INFO>())?;
            let record = unsafe { ptr::read_unaligned(header.as_ptr().cast::<FILE_ID_BOTH_DIR_INFO>()) };
            let name_start = offset + offset_of!(FILE_ID_BOTH_DIR_INFO, FileName);
            let name_end = name_start + record.FileNameLength as usize;
            let name = data.get(name_start..name_end)?;
            let special = FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT
                | FILE_ATTRIBUTE_COMPRESSED | FILE_ATTRIBUTE_SPARSE_FILE | FILE_ATTRIBUTE_ENCRYPTED;
            if record.FileAttributes & special == 0 && record.AllocationSize >= 0
                && record.EndOfFile >= 0 && record.FileId != 0 && name.len() % 2 == 0
            {
                let name: Vec<_> = name.chunks_exact(2).map(|pair| u16::from_le_bytes([pair[0], pair[1]])).collect();
                entries.insert(OsString::from_wide(&name), Allocation {
                    bytes: record.AllocationSize as u64,
                    length: record.EndOfFile as u64,
                    attributes: record.FileAttributes,
                    created: record.CreationTime as u64,
                    modified: record.LastWriteTime as u64,
                    file_id: record.FileId as u64,
                });
                if entries.len() > MAX_BATCH_FILES {
                    return None;
                }
            }
            let next = record.NextEntryOffset as usize;
            if next == 0 { break; }
            let next = offset.checked_add(next)?;
            if next < name_end || next <= offset || next >= data.len() { return None; }
            offset = next;
        }
    }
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
        if let Some((volume, entries)) = read_allocations(&paths) {
            let mut probe = DirectoryUsage { volume, entries, visited: 9 };
            for entry in fs::read_dir(&paths).unwrap() {
                let entry = entry.unwrap();
                let metadata = entry.metadata().unwrap();
                let from_dir = probe.file(&paths, &entry.file_name(), &metadata).unwrap();
                let from_handle = super::super::usage(&entry.path(), &metadata);
                assert_eq!(from_dir.bytes, from_handle.bytes);
                if let Some(identity) = from_handle.identity {
                    assert_eq!(from_dir.identity, Some(identity));
                }
            }
        }
        fs::remove_dir_all(paths).unwrap();
    }
}
