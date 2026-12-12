use std::process::Command;

#[test]
fn overlapping_watchers_serialize_and_refuse_local_edits() -> std::io::Result<()> {
    let status = Command::new(if cfg!(windows) { "python" } else { "python3" })
        .args(["-B", "-c", include_str!("watcher.py")])
        .status()?;
    assert!(status.success());
    Ok(())
}
