//! Directory custody snapshots preserve open reviews, audit order and journal tails.
use std::path::Path;
use worth_execution::{CancellationSource, ExecutionRequest, SerialMemoryBudget, SerialRequest};
use worth_query_host::facade::branches::ResumedReview;

use super::reviewing::{propose, proposed, retitle};
use super::*;

#[test]
fn reopen_restores_live_custody_and_audit_but_drops_cancelled_reviews_of_retired_branches() {
    let room = Stockroom::open(Some(home_path("branch-custody-checkpoint")), 0);
    let main = room.main();
    let retired = room.cut(main, "retired-source");
    room.edit(retired, "bolt", retitle("retiring bolt"));
    let request = SerialRequest::from_memory(
        SerialMemoryBudget::new(Some(64 << 20)),
        CancellationSource::new().token(),
        None,
    );
    let execution = ExecutionRequest::serial(&request);
    let live = room.cut(main, "live-source");
    room.edit(live, "bolt", retitle("live bolt"));
    let kept = proposed(propose(&room, main, live, "kept")).id();
    let path = room.path.as_ref().unwrap();
    let baseline = custody_bytes(path, room.home.checkpoint(&execution).unwrap().generation());
    let mut cancelled = Vec::new();
    for ordinal in 0..16 {
        let key = format!("cancel-{ordinal}");
        let proposal = proposed(propose(&room, main, retired, &key));
        cancelled.push(proposal.id());
        proposal
            .cancel(&room.session())
            .map_err(|(_, cause)| cause)
            .unwrap();
    }
    room.session()
        .branches()
        .delete_branch(&named("retired-source"))
        .unwrap();

    let compacted = custody_bytes(path, room.home.checkpoint(&execution).unwrap().generation());
    assert_eq!(
        compacted, baseline,
        "retired reviews must leave the selected custody section"
    );
    let tail = proposed(propose(&room, main, live, "tail")).id();
    let audit = |room: &Stockroom| {
        room.session()
            .branches()
            .audit_log(None, 256)
            .unwrap()
            .into_iter()
            .map(|row| (row.sequence(), row.operation(), row.branch().to_owned()))
            .collect::<Vec<_>>()
    };
    let before = audit(&room);
    assert!(before.len() > 16);
    let Stockroom { home, clock, path } = room;
    // Close by dropping the serving Home so this test leaves the chosen
    // checkpoint and its uncovered suffix in place.
    drop(home);
    let room = Stockroom {
        home: program::open(path.as_deref(), &clock, 0),
        clock,
        path,
    };
    let session = room.session();
    let branches = session.branches();
    assert_eq!(audit(&room), before);
    let mut trace = vec![serde_json::json!({})];
    for id in [kept, tail] {
        let admitted = matches!(branches.resume_review(id), Ok(ResumedReview::Proposed(_)));
        assert!(admitted);
        trace.push(serde_json::json!({
            "cancelled": false, "imported": false, "retired": false, "observed": admitted,
        }));
    }
    for id in cancelled {
        let resumed = branches.resume_review(id);
        let observed = resumed.is_ok();
        assert!(matches!(resumed, Err(BranchDenial::ReviewNotFound)));
        trace.push(serde_json::json!({
            "cancelled": true, "imported": false, "retired": true, "observed": observed,
        }));
    }
    if let Some(path) = std::env::var_os("WORTH_CUSTODY_CHECKPOINT_ITF") {
        std::fs::write(path, serde_json::json!({ "states": trace }).to_string()).unwrap();
    }
}

/// The physical record for this generation carries the manifest's Query
/// sections. Read their lengths independently of the custody fold.
fn custody_bytes(root: &Path, generation: u64) -> usize {
    const ANCHOR: &[u8] = b"WSANREC2home.checkpoint";
    let arenas = root.join("families/records/arenas");
    for file in std::fs::read_dir(arenas).unwrap() {
        let bytes = std::fs::read(file.unwrap().path()).unwrap();
        if let Some(size) = bytes
            .windows(ANCHOR.len())
            .enumerate()
            .find_map(|(at, magic)| {
                if magic != ANCHOR {
                    return None;
                }
                let frame = bytes.get(at..)?;
                let read = |at| Some(u64::from_le_bytes(frame.get(at..at + 8)?.try_into().ok()?));
                if read(40)? != generation {
                    return None;
                }
                let body = 96_usize
                    .checked_add(64_usize.checked_mul(usize::try_from(read(88)?).ok()?)?)?;
                let manifest =
                    frame.get(body..body.checked_add(usize::try_from(read(80)?).ok()?)?)?;
                if manifest.get(..14)? != b"WAPHCKP1\x05\0\0\0\x04\0" {
                    return None;
                }
                // This Home has no catalog forks. Its empty fork snapshot is
                // 56 bytes, preceded by the eight-byte Query split.
                let query = u64::from_le_bytes(manifest.get(46..54)?.try_into().ok()?);
                usize::try_from(query.checked_sub(8 + 56)?).ok()
            })
        {
            return size;
        }
    }
    panic!("generation {generation} has no custody snapshot");
}
