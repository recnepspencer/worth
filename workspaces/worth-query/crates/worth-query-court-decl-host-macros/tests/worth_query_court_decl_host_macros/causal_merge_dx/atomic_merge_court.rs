use super::sizing::{Deepen, Widen};
use super::*;
use serde_json::{json, Value};
use worth_query_host::facade::branches::{BranchName, MergeOutcome, PreviewOutcome};
use worth_query_host::facade::product::WorthQueryProductBranch as Branch;

pub(super) fn diverged(workshop: &Workshop, session: &Session<'_>) -> Branch {
    assert_eq!(measure(workshop, session, 2), 1);
    let branches = session.branches();
    let main = session.branch();
    let at = branches.observe(main).unwrap().revision();
    let side = branches
        .create_branch(main, &BranchName::new("side").unwrap(), at)
        .unwrap()
        .branch();
    session.run(Widen { part: 2, width: 4 }).unwrap();
    assert_eq!(measure(workshop, session, 2), 1);
    session
        .clone()
        .on_branch(side)
        .run(Deepen { part: 2, depth: 7 })
        .unwrap();
    side
}

pub(super) fn merge(session: &Session<'_>, side: Branch) -> MergeOutcome {
    let branches = session.branches();
    let main = session.branch();
    let preview = match branches.preview_merge(main, side) {
        Ok(PreviewOutcome::Preview(preview)) => preview,
        other => panic!("the disjoint edits have a reviewable merge: {other:?}"),
    };
    branches
        .merge(main, side, preview.review().unwrap())
        .unwrap()
}

pub(super) fn assert_target(session: &Session<'_>, depth: u64) {
    let authored = part(session, 2);
    assert_eq!((authored.width, authored.depth), (4, depth));
    assert_eq!(footprint(session, 2), Some(4 * depth));
}

pub(super) fn reopen(workshop: Workshop, directory: Option<&Path>) -> Workshop {
    if let Some(path) = directory {
        workshop.close();
        Workshop::open(Some(path))
    } else {
        workshop
    }
}

#[test]
fn reviewed_merge_has_one_composite_commit_after_reopen() {
    for directory in [None, Some(temp_home("reviewed-composite"))] {
        let workshop = Workshop::open(directory.as_deref());
        let session = workshop.session();
        let main = session.branch();
        let side = diverged(&workshop, &session);
        let branches = session.branches();
        let at = branches
            .open_change_stream(main, None)
            .unwrap()
            .checkpoint();
        let trace_dir = std::env::var_os("WORTH_DST_TRACE_DIR");
        let mut trace = Vec::new();
        if trace_dir.is_some() {
            trace.push(json!({
                "took": "Init", "width": 0, "depth": 0, "area": 0, "commits": 0,
            }));
            trace.push(json!({
                "took": "PrepareMerge",
                "width": part(&session, 2).width,
                "depth": part(&session.clone().on_branch(side), 2).depth,
                "area": 0,
                "commits": branches.open_change_stream(main, Some(at.clone())).unwrap().commits().len(),
            }));
        }
        let MergeOutcome::Merged {
            revision,
            recomputed,
            ..
        } = merge(&session, side)
        else {
            panic!("the reviewed merge settles");
        };
        assert!(recomputed.is_complete());
        assert_target(&session, 7);
        if trace_dir.is_some() {
            trace.push(settlement_observation(
                "MergeReturned",
                &session,
                branches
                    .open_change_stream(main, Some(at.clone()))
                    .unwrap()
                    .commits()
                    .len(),
            ));
        }
        drop(session);

        let workshop = reopen(workshop, directory.as_deref());
        let session = workshop.session();
        let branches = session.branches();
        assert_eq!(
            branches.observe(session.branch()).unwrap().revision(),
            revision
        );
        let commits = branches
            .open_change_stream(session.branch(), Some(at))
            .unwrap()
            .commits()
            .len();
        assert_eq!(commits, 1);
        assert_target(&session, 7);
        assert_eq!(measure(&workshop, &session, 2), 0);
        assert_eq!(
            branches.observe(session.branch()).unwrap().revision(),
            revision
        );
        if let Some(dir) = trace_dir {
            if directory.is_some() {
                trace.push(settlement_observation("Reopen", &session, commits));
            }
            write_settlement_trace(Path::new(&dir), directory.is_some(), trace);
        }
        drop(session);
        workshop.close();
        if let Some(path) = directory {
            std::fs::remove_dir_all(path).unwrap();
        }
    }
}

fn settlement_observation(took: &str, session: &Session<'_>, commits: usize) -> Value {
    let authored = part(session, 2);
    json!({
        "took": took, "width": authored.width, "depth": authored.depth,
        "area": footprint(session, 2).expect("published footprint"), "commits": commits,
    })
}

fn write_settlement_trace(dir: &Path, durable: bool, states: Vec<Value>) {
    let backend = if durable { "directory" } else { "memory" };
    let trace = json!({
        "#meta": { "format": "ITF" },
        "vars": ["took", "width", "depth", "area", "commits"],
        "states": states,
    });
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(
        dir.join(format!("atomic_settlement_{backend}.itf.json")),
        trace.to_string(),
    )
    .unwrap();
}
