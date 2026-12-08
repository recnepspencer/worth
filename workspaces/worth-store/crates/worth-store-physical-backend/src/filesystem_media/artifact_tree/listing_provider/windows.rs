use cap_std::fs::Dir;
use std::{fs, io, os::windows::ffi::OsStrExt, path::Path};

pub(in crate::filesystem_media::artifact_tree) struct DirectoryEntries {
    entries: fs::ReadDir,
    // cap's no-delete-sharing directory handle must remain live while the
    // handle-derived pathname is used. ReadDir is disposed before this handle.
    _directory: fs::File,
}

pub(in crate::filesystem_media::artifact_tree) fn open(
    directory: Dir,
) -> io::Result<DirectoryEntries> {
    let directory = directory.into_std_file();
    let path = winx::file::get_file_path(&directory)?;
    require_extended_absolute_path(&path)?;
    let entries = fs::read_dir(&path)?;
    Ok(DirectoryEntries {
        entries,
        _directory: directory,
    })
}

fn require_extended_absolute_path(path: &Path) -> io::Result<()> {
    // Preserve the handle-derived prefix verbatim. Stripping it turns extended
    // UNC paths into relative names and reintroduces current-directory lookup.
    let extended = path.as_os_str().encode_wide().take(4).eq([
        b'\\' as u16,
        b'\\' as u16,
        b'?' as u16,
        b'\\' as u16,
    ]);
    if extended && path.is_absolute() {
        Ok(())
    } else {
        Err(io::ErrorKind::InvalidData.into())
    }
}

impl Iterator for DirectoryEntries {
    type Item = io::Result<fs::DirEntry>;

    fn next(&mut self) -> Option<Self::Item> {
        self.entries.next()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handle_path_posture_preserves_extended_disk_and_unc_without_normalization() {
        for path in [r"\\?\C:\store\wal", r"\\?\UNC\server\share\store\wal"] {
            require_extended_absolute_path(Path::new(path)).unwrap();
        }
        for path in [r"C:\store\wal", r"UNC\server\share\wal", r"wal", ""] {
            assert_eq!(
                require_extended_absolute_path(Path::new(path))
                    .unwrap_err()
                    .kind(),
                io::ErrorKind::InvalidData
            );
        }
    }
}
