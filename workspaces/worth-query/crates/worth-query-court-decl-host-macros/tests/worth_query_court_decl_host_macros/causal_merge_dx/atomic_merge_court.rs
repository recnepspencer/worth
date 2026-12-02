use super::sizing::{Deepen, Widen};
use super::*;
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
    let Ok(PreviewOutcome::Preview(preview)) = branches.preview_merge(main, side) else {
        panic!("the disjoint edits have a reviewable merge");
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
        drop(session);

        let workshop = reopen(workshop, directory.as_deref());
        let session = workshop.session();
        let branches = session.branches();
        assert_eq!(
            branches.observe(session.branch()).unwrap().revision(),
            revision
        );
        assert_eq!(
            branches
                .open_change_stream(session.branch(), Some(at))
                .unwrap()
                .commits()
                .len(),
            1
        );
        assert_target(&session, 7);
        assert_eq!(measure(&workshop, &session, 2), 0);
        assert_eq!(
            branches.observe(session.branch()).unwrap().revision(),
            revision
        );
        drop(session);
        workshop.close();
        if let Some(path) = directory {
            std::fs::remove_dir_all(path).unwrap();
        }
    }
}
