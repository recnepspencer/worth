//! Merge requires complete writer attribution, including removed output links.
use super::{coupled_merge::*, schema::*, *};
use worth_query_host::facade::{
    branches::{BranchDenial, BranchRequestKey, MergeDenial, ProposeOutcome, RefSpec},
    product::WorthQueryProductBranch,
};

fn fork(session: &Session<'_>) -> (BranchName, WorthQueryProductBranch) {
    let branches = session.branches();
    let main = session.branch();
    let name = BranchName::new("side").unwrap();
    let side = branches
        .create_branch(main, &name, branches.observe(main).unwrap().revision())
        .unwrap()
        .branch();
    (name, side)
}

#[test]
fn a_coupled_unlink_of_a_common_link_is_set_aside_after_reopen() {
    coupled_unlink(false);
}

#[test]
fn a_link_created_then_unlinked_on_one_branch_stays_derived() {
    coupled_unlink(true);
}

fn coupled_unlink(create_on_side: bool) {
    let directory = super::super::test_directory::TestDirectory::new("coupled-unlink");
    for path in [None, Some(directory.path())] {
        let clock = WorthQueryAdmissionClock::system();
        let home = program::open(path, &clock);
        let session = home.local_session(program::local_owner(), &clock).unwrap();
        coupled_edit(&session, 1, true, 2);
        let base = observe(&session, "base");
        let [a, b, c] = base.nodes;
        let (side_name, side) = fork(&session);
        let incoming = session.clone().on_branch(side);
        coupled_edit(&session, 2, false, 1);
        let left = if create_on_side {
            coupled_edit(&incoming, 3, true, 1);
            assert_links(
                &observe(&incoming, "created-link"),
                vec![(a, b), (b, c), (c, b)],
            );
            REMOVE_NEW_LINK
        } else {
            REMOVE_BASE_LINK
        };
        coupled_edit(&incoming, 4, true, left);
        let remaining = if create_on_side {
            vec![(a, b), (b, c)]
        } else {
            vec![(b, c)]
        };
        assert_links(&observe(&incoming, "unlinked"), remaining);
        drop(incoming);
        drop(session);

        let home = reopen(home, path, &clock);
        let session = home.local_session(program::local_owner(), &clock).unwrap();
        merge(&session, side_name);
        assert_inputs(&session, (left, 1));
        assert_eq!(
            observe(&session, "fresh-output"),
            actions::Observation {
                links: vec![(a, c)],
                ..base
            }
        );
        drop(session);
        close(home);
    }
}

#[test]
fn a_record_written_by_an_author_and_a_producer_refuses_merge() {
    authored_output_note_refuses_merge(EDIT_OUTPUT_NOTE, 10);
}

#[test]
fn an_authored_write_to_a_preserved_output_refuses_merge() {
    authored_output_note_refuses_merge(EDIT_PRESERVED_OUTPUT_NOTE, 0);
}

fn authored_output_note_refuses_merge(note: u64, score: u64) {
    let directory = super::super::test_directory::TestDirectory::new("coupled-output-note");
    let path = Some(directory.path());
    let clock = WorthQueryAdmissionClock::system();
    let home = program::open(path, &clock);
    let session = home.local_session(program::local_owner(), &clock).unwrap();
    coupled_edit(&session, 1, true, 2);
    let (side_name, side) = fork(&session);
    coupled_edit(&session, 2, false, 1);
    let incoming = session.clone().on_branch(side);
    coupled_edit(&incoming, 3, true, note);
    let output = observe(&incoming, "authored-note");
    assert_eq!(output.node_one_values, (note, score));
    if note == EDIT_PRESERVED_OUTPUT_NOTE {
        let [a, b, c] = output.nodes;
        assert_links(&output, vec![(a, b), (b, c), (c, b)]);
    }
    assert_unattributed(&session, side);
    drop(incoming);
    drop(session);

    let home = reopen(home, path, &clock);
    let session = home.local_session(program::local_owner(), &clock).unwrap();
    let side = session
        .branches()
        .resolve_ref(&RefSpec::Branch(side_name))
        .unwrap()
        .branch();
    let incoming = session.clone().on_branch(side);
    assert_eq!(observe(&incoming, "reopened-note"), output);
    assert_unattributed(&session, side);
    drop(incoming);
    drop(session);
    close(home);
}

fn assert_unattributed(session: &Session<'_>, side: WorthQueryProductBranch) {
    let main = session.branch();
    let branches = session.branches();
    let heads = || [main, side].map(|branch| branches.observe(branch).unwrap().revision());
    let before = heads();
    let preview = branches.preview_merge(main, side);
    assert!(
        matches!(
            preview,
            Err(BranchDenial::Merge(
                MergeDenial::DerivedOutputMergeNotYetAdmitted
            ))
        ),
        "{preview:?}"
    );
    assert_eq!(heads(), before);
}

#[test]
fn an_owned_producer_cannot_merge_an_application_creation_outside_its_output() {
    let clock = WorthQueryAdmissionClock::system();
    let home = program::open(None, &clock);
    let session = home.local_session(program::local_owner(), &clock).unwrap();
    coupled_edit(&session, 1, true, 2);
    let (_, side) = fork(&session);
    coupled_edit(&session, 2, false, 1);
    let incoming = session.clone().on_branch(side);
    coupled_edit(&incoming, 3, true, CREATE_UNCLAIMED_GRAPH);
    let extra = incoming.query(ReadGraph { graph: 3 }).unwrap();
    assert_eq!(extra.len(), 1);
    assert_eq!(extra[0].left, 5);
    assert_unattributed(&session, side);
    drop(incoming);
    drop(session);
    close(home);
}

#[test]
fn an_unowned_participant_beside_an_owned_output_refuses_merge() {
    use super::unowned_output::{ReadScore, ScoreGraph};
    use actions::EditAndDerive;
    use worth_query_host::facade::application_entry::WorthQueryEditEnvelopeOutcome;

    let directory = super::super::test_directory::TestDirectory::new("coupled-unowned");
    let path = Some(directory.path());
    let clock = WorthQueryAdmissionClock::system();
    let home = program::open(path, &clock);
    let session = home.local_session(program::local_owner(), &clock).unwrap();
    coupled_edit(&session, 1, true, 2);
    let (side_name, side) = fork(&session);
    coupled_edit(&session, 2, false, 1);
    let incoming = session.clone().on_branch(side);
    let head = || incoming.branches().observe(side).unwrap().revision();
    let before = head();
    let outcome = incoming
        .batch()
        .ordered()
        .run(3_u64, |draft| {
            draft.push_stage::<NodeGraph, _>(EditAndDerive {
                graph: 1,
                left: true,
                value: 1,
            });
            draft.push_stage::<ScoreGraph, _>(EditAndDerive {
                graph: 2,
                left: true,
                value: 7,
            });
            Ok::<(), std::convert::Infallible>(())
        })
        .unwrap()
        .unwrap();
    assert!(
        matches!(outcome, WorthQueryEditEnvelopeOutcome::Committed(_)),
        "{outcome:?}"
    );
    drop(outcome);
    assert_eq!(head().get(), before.get() + 1);
    let score = incoming.query(ReadScore { node: 4 }).unwrap();
    assert_eq!(score.len(), 1);
    assert_eq!(score[0].score, 7);
    assert_unattributed(&session, side);
    drop(incoming);
    drop(session);

    let home = reopen(home, path, &clock);
    let session = home.local_session(program::local_owner(), &clock).unwrap();
    let side = session
        .branches()
        .resolve_ref(&RefSpec::Branch(side_name))
        .unwrap()
        .branch();
    assert_unattributed(&session, side);
    drop(session);
    close(home);
}

#[test]
fn approval_resolves_a_shared_authored_field_and_settles_ordinary_outputs() {
    let clock = WorthQueryAdmissionClock::system();
    let home = program::open(None, &clock);
    let session = home.local_session(program::local_owner(), &clock).unwrap();
    coupled_edit(&session, 1, false, 1);
    let [a, _, c] = observe(&session, "approval-base").nodes;
    let (_, side) = fork(&session);
    coupled_edit(&session, 2, true, 6);
    coupled_edit(&session.clone().on_branch(side), 3, true, 1);
    let branches = session.branches();
    let main = session.branch();
    let at = branches.observe(main).unwrap().revision();
    let key = |name| BranchRequestKey::new(name).unwrap();
    let ProposeOutcome::Conflicted(mut review) = branches
        .propose_merge(main, at, side, key("propose graph"))
        .unwrap()
    else {
        panic!("the two authored values require a resolution");
    };
    let conflict = review.next_unresolved(&session).unwrap().unwrap();
    review
        .resolve_field(&session, conflict.take_source().unwrap())
        .unwrap();
    assert!(review.next_unresolved(&session).unwrap().is_none());
    let proposal = review
        .seal(&session)
        .map_err(|(_, denial)| denial)
        .unwrap()
        .submit_proposal(&session)
        .map_err(|(_, denial)| denial)
        .unwrap();
    let digest = branches.review_packet(proposal.id()).unwrap().digest();
    let approved = branches
        .approve_merge(main, &proposal, digest, at, key("approve graph"))
        .unwrap();
    assert_eq!(approved.settled_revision().get(), at.get() + 1);
    assert_inputs(&session, (1, 1));
    assert_links(&observe(&session, "approved-output"), vec![(a, c)]);
    drop(session);
    close(home);
}
