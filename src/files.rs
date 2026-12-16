//! The files that processes have open.

use std::fs;
use std::os::unix::fs::MetadataExt;

use crate::process::{field, read_lossy, sanitize};

#[derive(Debug, Clone)]
pub struct OpenFile {
    pub path: String,
    pub size_kib: u64,
    pub reads: bool,
    pub writes: bool,
    /// Removed from its folder, but still taking up space.
    pub deleted: bool,
    /// The filesystem it is on.
    pub device: u64,
}

/// Whether the flags of a file descriptor allow reading and writing.
fn access(flags: u32) -> (bool, bool) {
    match flags & 3 {
        0 => (true, false),
        1 => (false, true),
        _ => (true, true),
    }
}

/// The regular files a process has open, each path once. `None` if we may not
/// look.
pub fn open_files(pid: u32) -> Option<Vec<OpenFile>> {
    let entries = fs::read_dir(format!("/proc/{pid}/fd")).ok()?;
    let mut files: Vec<OpenFile> = Vec::new();
    for entry in entries.flatten() {
        let Ok(link) = fs::read_link(entry.path()) else {
            continue;
        };
        // Sockets and pipes have no path.
        if !link.is_absolute() {
            continue;
        }
        // Follows the descriptor to the file itself, even if it was renamed.
        let Ok(metadata) = fs::metadata(entry.path()) else {
            continue;
        };
        if !metadata.is_file() {
            continue;
        }
        let number = entry.file_name();
        let info = read_lossy(&format!("/proc/{pid}/fdinfo/{}", number.to_string_lossy()));
        let flags = info
            .as_deref()
            .and_then(|info| u32::from_str_radix(field(info, "flags")?.trim(), 8).ok());
        let (reads, writes) = access(flags.unwrap_or(0));
        let deleted = metadata.nlink() == 0;
        let mut path = link.to_string_lossy().into_owned();
        if deleted {
            if let Some(name) = path.strip_suffix(" (deleted)") {
                path = name.to_string();
            }
        }
        let path = sanitize(&path);
        match files
            .iter_mut()
            .find(|f| f.path == path && f.device == metadata.dev())
        {
            Some(file) => {
                file.reads |= reads;
                file.writes |= writes;
            }
            None => files.push(OpenFile {
                path,
                size_kib: metadata.len().div_ceil(1024),
                reads,
                writes,
                deleted,
                device: metadata.dev(),
            }),
        }
    }
    Some(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_access_modes() {
        assert_eq!(access(0o100000), (true, false));
        assert_eq!(access(0o100001), (false, true));
        assert_eq!(access(0o2), (true, true));
    }

    #[test]
    fn notices_deleted_files() {
        let path = std::env::temp_dir().join(format!("neops-test-{}", std::process::id()));
        let mut file = fs::File::create(&path).unwrap();
        std::io::Write::write_all(&mut file, &[1; 3000]).unwrap();
        let find = |deleted| {
            open_files(std::process::id())
                .unwrap()
                .into_iter()
                .find(|f| {
                    f.path
                        .ends_with(&format!("neops-test-{}", std::process::id()))
                })
                .filter(|f| f.deleted == deleted)
        };
        let before = find(false).unwrap();
        assert_eq!(
            (before.size_kib, before.writes, before.reads),
            (3, true, false)
        );
        fs::remove_file(&path).unwrap();
        assert!(find(true).is_some());
    }
}
