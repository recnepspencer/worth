//! Ordinary coupled edits on two branches settle their derived links afresh.
use super::*;
use actions::EditAndDerive;
use schema::ReadGraph;
use worth_query_host::facade::{
    application_entry::WorthQueryEditEnvelopeOutcome,
    branches::{AspectValue, ProductRevision, RefSpec},
    historical_cursor::EntityId,
};

#[test]
fn ordinary_coupled_edits_merge_in_memory() {
    merge_coupled_edits(None);
}

#[test]
fn ordinary_coupled_edits_merge_across_directory_reopen() {
    let directory = super::super::test_directory::TestDirectory::new("coupled-merge-relations");
    merge_coupled_edits(Some(directory.path()));
}

fn merge_coupled_edits(path: Option<&Path>) {
    let clock = WorthQueryAdmissionClock::system();
    let home = program::open(path, &clock);
    let session = home.local_session(program::local_owner(), &clock).unwrap();
    coupled_edit(&session, 1, true, 2);
    assert_inputs(&session, (2, 0));
    let base = observe(&session, "base-output");
    let [a, b, c] = base.nodes;
    assert_links(&base, vec![(a, b), (b, c)]);
    assert_eq!(base.annotation.len(), 1);
    assert_eq!(base.annotation[0].endpoints, (c, a));

    let main = session.branch();
    let side_name = BranchName::new("side").unwrap();
    let branches = session.branches();
    let side = branches
        .create_branch(main, &side_name, branches.observe(main).unwrap().revision())
        .unwrap()
        .branch();
    coupled_edit(&session, 2, true, 1);
    let side_session = session.clone().on_branch(side);
    coupled_edit(&side_session, 3, false, 1);
    assert_inputs(&session, (1, 0));
    assert_inputs(&side_session, (2, 1));
    let target = observe(&session, "target-output");
    let incoming = observe(&side_session, "source-output");
    assert_links(&target, vec![(a, b), (b, c), (c, b)]);
    assert_links(&incoming, vec![(a, b), (b, c), (b, a)]);
    assert_eq!(target.nodes, base.nodes);
    assert_eq!(incoming.nodes, base.nodes);
    assert_eq!(target.annotation, base.annotation);
    assert_eq!(incoming.annotation, base.annotation);
    drop(side_session);
    drop(session);

    let home = reopen(home, path, &clock);
    let session = home.local_session(program::local_owner(), &clock).unwrap();
    let revision = merge(&session, side_name);
    let expected = actions::Observation {
        links: vec![(a, c)],
        ..base
    };
    assert_inputs(&session, (1, 1));
    assert_eq!(observe(&session, "merged-output"), expected);
    drop(session);

    let home = reopen(home, path, &clock);
    let session = home.local_session(program::local_owner(), &clock).unwrap();
    assert_eq!(
        session
            .branches()
            .observe(session.branch())
            .unwrap()
            .revision(),
        revision
    );
    assert_inputs(&session, (1, 1));
    assert_eq!(observe(&session, "reopened-output"), expected);

    let undo = session.undo();
    let undone = undo.undo(undo.cursor().unwrap().head).unwrap();
    assert_inputs(&session, (1, 0));
    assert_eq!(observe(&session, "undone-output"), target);
    undo.redo(undone.current_head).unwrap();
    assert_inputs(&session, (1, 1));
    assert_eq!(observe(&session, "redone-output"), expected);
    drop(session);
    close(home);
}

pub(super) fn coupled_edit(session: &Session<'_>, key: u64, left: bool, value: u64) {
    let head = || {
        session
            .branches()
            .observe(session.branch())
            .unwrap()
            .revision()
    };
    let before = head();
    let outcome = session
        .batch()
        .ordered()
        .run(key, |draft| {
            draft.push_stage::<NodeGraph, _>(EditAndDerive {
                graph: 1,
                left,
                value,
            });
            Ok::<(), std::convert::Infallible>(())
        })
        .unwrap()
        .unwrap();
    assert!(
        matches!(outcome, WorthQueryEditEnvelopeOutcome::Committed(_)),
        "{outcome:?}"
    );
    assert_eq!(head().get(), before.get() + 1);
}

pub(super) fn merge(session: &Session<'_>, side: BranchName) -> ProductRevision {
    let branches = session.branches();
    let main = session.branch();
    let side = branches
        .resolve_ref(&RefSpec::Branch(side))
        .unwrap()
        .branch();
    let before = branches.observe(main).unwrap().revision();
    let preview = match branches.preview_merge(main, side) {
        Ok(PreviewOutcome::Preview(preview)) => preview,
        result => panic!("the ordinary coupled edits produce a merge preview: {result:?}"),
    };
    let [derived] = preview.derived_outputs() else {
        panic!(
            "the preview owes one graph output: {:?}",
            preview.derived_outputs()
        );
    };
    assert_eq!(derived.family(), "fresh-relation.nodes");
    assert_eq!(derived.key(), Some(&AspectValue::UInt64(1)));
    let merged = branches
        .merge(main, side, preview.review().unwrap())
        .unwrap();
    let MergeOutcome::Merged {
        revision,
        recomputed,
        ..
    } = merged
    else {
        panic!("the ordinary coupled edits settle: {merged:?}");
    };
    assert!(recomputed.is_complete());
    let [output] = recomputed.recomputed() else {
        panic!("the graph output settles in the merge: {recomputed:?}");
    };
    assert_eq!(output.key(), &AspectValue::UInt64(1));
    assert_eq!(revision.get(), before.get() + 1);
    revision
}

pub(super) fn assert_inputs(session: &Session<'_>, expected: (u64, u64)) {
    let rows = session.query(ReadGraph { graph: 1 }).unwrap();
    let [row] = rows.as_slice() else {
        panic!("expected one authored graph: {rows:?}");
    };
    assert_eq!((row.left, row.right), expected);
}

pub(super) fn assert_links(
    observed: &actions::Observation,
    mut expected: Vec<(EntityId, EntityId)>,
) {
    expected.sort_unstable();
    assert_eq!(observed.links, expected);
}
