pub(crate) use std::path::Path;

pub(crate) fn collect_files(
    root: &Path,
    directory: &Path,
    files: &mut Vec<(String, Vec<u8>)>,
) -> Result<(), String> {
    let mut entries = std::fs::read_dir(directory)
        .map_err(|error| format!("read parent history directory {directory:?}: {error}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("read parent history entry: {error}"))?;
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries {
        let path = entry.path();
        if entry
            .file_type()
            .map_err(|error| format!("read parent history file type: {error}"))?
            .is_dir()
        {
            collect_files(root, &path, files)?;
        } else if path.is_file() {
            if path
                .file_name()
                .is_some_and(|name| name.to_string_lossy().ends_with(".lock"))
            {
                continue;
            }
            let relative = path
                .strip_prefix(root)
                .map_err(|error| format!("relative parent history path: {error}"))?
                .to_string_lossy()
                .replace('\\', "/");
            let bytes = std::fs::read(&path)
                .map_err(|error| format!("read parent history artifact {path:?}: {error}"))?;
            files.push((relative, bytes));
        }
    }
    Ok(())
}
