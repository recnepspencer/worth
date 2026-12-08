use std::{
    fs,
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    time::Duration,
};

use worth_query_host::facade::storage::{
    IntegrityFinding, PhysicalDamageCause, PhysicalIntegrityRejection, ScrubBudget,
};

use super::{program::BoardHome, Board};

const BUDGET: ScrubBudget = ScrubBudget {
    max_bytes_read: 128 * 1024,
    max_duration: Duration::from_secs(5),
};

#[test]
fn memory_home_has_no_media_to_scrub() {
    let board = Board::open(0);
    assert!(board
        .home
        .storage()
        .scrub_step(None, BUDGET)
        .unwrap()
        .is_none());
}

#[test]
fn directory_home_scrub_reports_page_corruption_in_fresh_media() {
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("home-scrub-{}", std::process::id()));
    let _ = fs::remove_dir_all(&path);
    let board = Board::open_at(Some(path.clone()), 0);
    board.open_task(
        board.owner().branch(),
        super::PUBLIC_SPRINT,
        "INTEGRITY-1",
        3,
    );
    let request = worth_execution::SerialRequest::from_memory(
        worth_execution::SerialMemoryBudget::new(Some(64 << 20)),
        worth_execution::CancellationSource::new().token(),
        None,
    );
    board
        .home
        .checkpoint(&worth_execution::ExecutionRequest::serial(&request))
        .unwrap();

    let (pages, findings) = scrub(&board.home);
    assert!(pages > 0);
    assert!(findings.is_empty(), "{findings:?}");

    let segment = find_segment(&path);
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

    let (_, findings) = scrub(&board.home);
    assert!(
        findings.iter().any(|finding| {
            matches!(finding.rejection(), PhysicalIntegrityRejection::Damaged(damage)
            if damage.cause() == PhysicalDamageCause::ChecksumMismatch
            && damage.scope().page_identity().is_some()
            && damage.damaged_range().offset() <= offset
            && offset < damage.damaged_range().end_exclusive())
        }),
        "{findings:?}"
    );

    drop(board);
    fs::remove_dir_all(path).unwrap();
}

fn find_segment(root: &Path) -> PathBuf {
    let mut roots = vec![root.to_owned()];
    roots.extend(
        fs::read_dir(root)
            .unwrap()
            .map(|entry| entry.unwrap().path()),
    );
    let directory = roots
        .iter()
        .map(|root| root.join("families/records/segments"))
        .find(|path| path.is_dir())
        .expect("Directory Home segment directory");
    fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "pages"))
        .max()
        .expect("materialized page")
}

fn scrub(home: &BoardHome) -> (u64, Vec<IntegrityFinding>) {
    let mut pages = 0;
    let mut findings = Vec::new();
    let mut cursor = None;
    for _ in 0..64 {
        let mut step = home.storage().scrub_step(cursor, BUDGET).unwrap().unwrap();
        assert!(step.bytes_read <= BUDGET.max_bytes_read);
        let mut out = Vec::new();
        step.write_ndjson_line(&mut out).unwrap();
        let wire: serde_json::Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(
            wire["findings"].as_array().unwrap().len(),
            step.findings.len()
        );
        pages += step.pages_verified;
        findings.append(&mut step.findings);
        cursor = step.cursor;
        if cursor.is_none() {
            return (pages, findings);
        }
    }
    panic!("the bounded scrub never completed");
}
