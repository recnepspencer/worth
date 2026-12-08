use super::board::Board;
use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    process::Command,
};
use worth_query_host::facade::DEFAULT_HOST_EXECUTION_POLICY;

#[test]
fn scrub_cli_emits_ndjson_and_leaves_the_directory_untouched() {
    let board = Board::open("scrub-operator");
    board.open_task(board.main(), "SCRUB-1");
    board.home.retire(DEFAULT_HOST_EXECUTION_POLICY).unwrap();

    let root = store_root(&board.path);
    let healthy = snapshot(&root);
    let lines = run_scrub(&root, 0);
    assert!(lines
        .iter()
        .any(|step| step["pages_verified"].as_u64().unwrap() > 0));
    assert!(lines
        .iter()
        .all(|step| step["findings"].as_array().unwrap().is_empty()));
    assert_eq!(snapshot(&root), healthy);

    let segment = fs::read_dir(root.join("families/records/segments"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "pages"))
        .max()
        .expect("a materialized page");
    let mut file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&segment)
        .unwrap();
    let offset = file.seek(SeekFrom::End(-1)).unwrap();
    let mut byte = [0];
    file.read_exact(&mut byte).unwrap();
    file.seek(SeekFrom::Start(offset)).unwrap();
    file.write_all(&[byte[0] ^ 1]).unwrap();
    file.sync_all().unwrap();
    drop(file);

    let damaged = snapshot(&root);
    let lines = run_scrub(&root, 1);
    let finding = lines
        .iter()
        .flat_map(|step| step["findings"].as_array().unwrap())
        .find(|row| row["outcome"]["cause"] == "checksum_mismatch")
        .expect("a typed checksum finding");
    assert!(finding["path"]
        .as_str()
        .unwrap()
        .ends_with(segment.file_name().unwrap().to_str().unwrap()));
    let range = &finding["outcome"]["damaged_range"];
    let start = range["offset"].as_u64().unwrap();
    assert!(start <= offset && offset < start + range["length"].as_u64().unwrap());
    assert_eq!(snapshot(&root), damaged);
    fs::remove_dir_all(board.path).unwrap();
}

fn run_scrub(root: &Path, status: i32) -> Vec<serde_json::Value> {
    let output = Command::new(env!("CARGO_BIN_EXE_worth-devtools"))
        .args(["store", "scrub"])
        .arg(root)
        .args(["--json", "--max-bytes-per-step", "131072"])
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(status),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let lines = std::str::from_utf8(&output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(lines.last().unwrap()["complete"], true);
    assert!(lines
        .iter()
        .all(|line| line["protocol"] == "store.physical.integrity-observation"));
    assert!(lines
        .iter()
        .all(|line| line["bytes_read"].as_u64().unwrap() <= 131072));
    lines
}

fn store_root(path: &Path) -> PathBuf {
    if path.join("families/records/bootstrap.catalog").is_file() {
        return path.to_owned();
    }
    fs::read_dir(path)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.join("families/records/bootstrap.catalog").is_file())
        .expect("Directory Home's Store root")
}

fn snapshot(path: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    fn visit(path: &Path, files: &mut BTreeMap<PathBuf, Option<Vec<u8>>>) {
        for entry in fs::read_dir(path).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            let bytes = if entry.file_type().unwrap().is_dir() {
                visit(&path, files);
                None
            } else {
                Some(fs::read(&path).unwrap())
            };
            files.insert(path, bytes);
        }
    }
    let mut files = BTreeMap::new();
    visit(path, &mut files);
    files
}
