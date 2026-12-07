//! Persistent names follow the exact materialized commit selected by approval.
use super::actions::{Change, EditPart};
use super::reconciliation::{at, birth, cut, edit, part, Session};
use super::*;
use worth_execution::{CancellationSource, ExecutionRequest, SerialMemoryBudget, SerialRequest};
use worth_query_decl::facade::application_query::HistoryRefValue;
use worth_query_host::facade::branches::{
    BranchName, BranchRequestKey, MaterializedReview, MergeProposal, ProposeOutcome, ResumedReview,
};
use worth_query_host::facade::product::WorthQueryProductBranch as Branch;
use worth_query_host::facade::SessionNamingReadDenial;

const ORIGINAL: &str = "original";
const INCOMING: &str = "incoming";
const RESTORED: &str = "restored";

struct ReviewNames {
    retired: WorthQueryName<Part>,
    born: WorthQueryName<Part>,
}

type Home = WorthQueryApplicationHome<PartSchema, PartProgram>;

#[test]
fn memory_approval_selects_candidate_birth_and_retirement() {
    let clock = WorthQueryAdmissionClock::system();
    let home = open(None, &clock);
    let session = home.session(authenticated(&home, &clock));
    let names = approve_with_named_changes(&session);
    assert_approval_and_restore(&session, &names);
}

#[test]
fn warm_directory_approval_selects_candidate_birth_and_retirement() {
    let clock = WorthQueryAdmissionClock::system();
    let path = super::super::home_path("named-review-warm");
    let home = open(Some(&path), &clock);
    let session = home.session(authenticated(&home, &clock));
    let (proposal, candidate, names) = review_named_changes(&session);
    let sibling = cut(&session, session.branch(), "sibling");
    checkpoint(&home);
    approve(&session, &proposal, candidate);
    assert_pre_review_names(&session, sibling, &names);
    assert_approval_and_restore(&session, &names);
}

#[test]
fn reopened_approval_selects_names_through_undo_and_redo() {
    let clock = WorthQueryAdmissionClock::system();
    let path = super::super::home_path("named-review-cold");
    let home = open(Some(&path), &clock);
    let session = home.session(authenticated(&home, &clock));
    let names = approve_with_named_changes(&session);
    let approved = session.branches().disclose_head(session.branch()).unwrap();
    drop(session);
    drop(home);

    let home = open(Some(&path), &clock);
    let session = home.session(authenticated(&home, &clock));
    assert_eq!(
        session.branches().disclose_head(session.branch()).unwrap(),
        approved
    );
    assert_pre_review_names(&session, branch(&session, "sibling"), &names);
    assert_approval_and_restore(&session, &names);
    edit(&session, session.branch(), INCOMING, Change::Amend(3));
    assert_undo_and_redo(&session, &names, approved);
    checkpoint(&home);
    drop(session);
    drop(home);

    let home = open(Some(&path), &clock);
    let session = home.session(authenticated(&home, &clock));
    assert_restored_names(&session, &names);
    assert_undo_and_redo(&session, &names, approved);
    assert_pre_review_names(&session, branch(&session, "sibling"), &names);
}

#[test]
fn cancelling_a_materialized_review_leaves_the_target_names_at_its_own_head() {
    let clock = WorthQueryAdmissionClock::system();
    let path = super::super::home_path("named-review-cancelled");
    let home = open(Some(&path), &clock);
    let session = home.session(authenticated(&home, &clock));
    let (review, candidate, names) = review_named_changes(&session);
    let id = review.id();
    let ResumedReview::Proposed(review) = session.branches().resume_review(id).unwrap() else {
        panic!("the materialized review remains proposed");
    };
    review.cancel(&session).map_err(|(_, cause)| cause).unwrap();
    assert!(session.branches().observe(candidate).is_err());
    assert_pre_review_names(&session, session.branch(), &names);
    drop(session);
    drop(home);

    let home = open(Some(&path), &clock);
    let session = home.session(authenticated(&home, &clock));
    assert!(matches!(
        session.branches().resume_review(id),
        Ok(ResumedReview::Cancelled)
    ));
    assert_pre_review_names(&session, session.branch(), &names);
}

#[test]
fn approval_replaces_an_undone_line_and_reopens_with_the_candidates_names() {
    let clock = WorthQueryAdmissionClock::system();
    let path = super::super::home_path("named-review-after-undo");
    let home = open(Some(&path), &clock);
    let session = home.session(authenticated(&home, &clock));
    let main = session.branch();
    birth(&session, main, ORIGINAL, ORIGINAL);
    birth(&session, main, "anchor", "anchor");
    let retired = part(&session, main, ORIGINAL).unwrap()[0].name;
    let source = cut(&session, main, "source");
    edit(&session, source, ORIGINAL, Change::Delete);
    birth(&session, source, INCOMING, INCOMING);
    edit(&session, main, "anchor", Change::Amend(2));
    birth(&session, main, "abandoned", "abandoned");
    let undo = session.undo();
    let abandoned = undo.cursor().unwrap().head;
    undo.undo(abandoned).unwrap();

    let (proposal, candidate) = materialize(&session, source);
    let born = part(&session, candidate.branch(), INCOMING).unwrap()[0].name;
    assert!(candidate.review_branch_head.ordinal() > abandoned.selected_commit().ordinal());
    approve(&session, &proposal, candidate.branch());
    assert!(!session.undo().cursor().unwrap().can_redo);
    drop(session);
    drop(home);

    let home = open(Some(&path), &clock);
    let session = home.session(authenticated(&home, &clock));
    assert_absent(&session, session.branch(), "abandoned");
    assert_name_available(&session, session.branch(), "abandoned");
    assert_approval_and_restore(&session, &ReviewNames { retired, born });
}

#[test]
fn redo_of_an_attribute_only_approval_keeps_names_and_groups_after_checkpoint() {
    let clock = WorthQueryAdmissionClock::system();
    let path = super::super::home_path("named-review-redo-attributes");
    let home = open(Some(&path), &clock);
    let session = home.session(authenticated(&home, &clock));
    let main = session.branch();
    for number in ["left", "right"] {
        birth(&session, main, number, number);
    }
    edit(&session, main, "left", Change::GroupWith("right".into()));
    let left = part(&session, main, "left").unwrap().remove(0);
    let right = part(&session, main, "right").unwrap().remove(0);
    assert!(left.assembly.is_some());
    let source = cut(&session, main, "source");
    edit(&session, source, "left", Change::Amend(3));
    edit(&session, main, "right", Change::Amend(2));
    let (proposal, candidate) = materialize(&session, source);
    approve(&session, &proposal, candidate.branch());
    let approved = session.branches().disclose_head(main).unwrap();
    let undo = session.undo();
    undo.undo(undo.cursor().unwrap().head).unwrap();
    assert_eq!(part(&session, main, "left").unwrap()[0].value, 1);
    checkpoint(&home);
    drop(session);
    drop(home);

    let home = open(Some(&path), &clock);
    let session = home.session(authenticated(&home, &clock));
    let main = session.branch();
    let undo = session.undo();
    undo.redo(undo.cursor().unwrap().head).unwrap();
    assert_eq!(session.branches().disclose_head(main).unwrap(), approved);
    for (before, value) in [(left, 3), (right, 2)] {
        let after = part(&session, main, &before.part_number).unwrap().remove(0);
        assert_eq!(
            (after.name, after.assembly, after.value),
            (before.name, before.assembly, value)
        );
    }
}

fn approve_with_named_changes(session: &Session<'_>) -> ReviewNames {
    let (proposal, candidate, names) = review_named_changes(session);
    let sibling = cut(session, session.branch(), "sibling");
    approve(session, &proposal, candidate);
    assert_pre_review_names(session, sibling, &names);
    names
}

fn review_named_changes(session: &Session<'_>) -> (MergeProposal<PartSchema>, Branch, ReviewNames) {
    let main = session.branch();
    birth(session, main, ORIGINAL, ORIGINAL);
    birth(session, main, "anchor", "anchor");
    let retired = part(session, main, ORIGINAL).unwrap()[0].name;
    let source = cut(session, main, "source");
    edit(session, source, ORIGINAL, Change::Delete);
    birth(session, source, INCOMING, INCOMING);
    edit(session, main, "anchor", Change::Amend(2));

    let (review, materialized) = materialize(session, source);
    let candidate = materialized.branch();
    let born = part(session, candidate, INCOMING).unwrap()[0].name;
    assert_eq!(born, part(session, source, INCOMING).unwrap()[0].name);
    assert_absent(session, candidate, ORIGINAL);
    let names = ReviewNames { retired, born };
    assert_pre_review_names(session, main, &names);
    (review, candidate, names)
}

fn materialize(
    session: &Session<'_>,
    source: Branch,
) -> (MergeProposal<PartSchema>, MaterializedReview) {
    let main = session.branch();
    let branches = session.branches();
    let ProposeOutcome::Proposed(review) = branches
        .propose_merge(main, at(session, main), source, key("propose"))
        .unwrap()
    else {
        panic!("the independent edits produce a review");
    };
    let candidate = branches.materialize_review(review.id()).unwrap();
    (review, candidate)
}

fn approve(session: &Session<'_>, proposal: &MergeProposal<PartSchema>, candidate: Branch) {
    let main = session.branch();
    let branches = session.branches();
    let inspected = branches.disclose_head(candidate).unwrap();
    let packet = branches.review_packet(proposal.id()).unwrap();
    let outcome = branches
        .approve_merge(
            main,
            proposal,
            packet.digest(),
            at(session, main),
            key("approve"),
        )
        .unwrap();
    assert_eq!(outcome.settled_commit(), Some(&inspected));
    assert!(branches.observe(candidate).is_err());
}

fn assert_approval_and_restore(session: &Session<'_>, names: &ReviewNames) {
    let before_restore = part(session, session.branch(), INCOMING);
    let restored = session.run(EditPart {
        number: RESTORED.into(),
        change: Change::Birth {
            occurrence: ORIGINAL.into(),
        },
    });
    assert!(
        before_restore.is_ok() && restored.is_ok(),
        "candidate name read: {before_restore:?}, re-birth: {restored:?}"
    );
    assert_eq!(before_restore.unwrap()[0].name, names.born);
    assert_restored_names(session, names);
}

fn assert_undo_and_redo(session: &Session<'_>, names: &ReviewNames, approved: HistoryRefValue) {
    let main = session.branch();
    let undo = session.undo();
    let edited = undo.cursor().unwrap().head;
    let restored = undo.undo(edited).unwrap().current_head;
    assert_restored_names(session, names);
    assert_eq!(part(session, main, INCOMING).unwrap()[0].value, 1);
    let selected = undo.undo(restored).unwrap().current_head;
    assert_eq!(session.branches().disclose_head(main).unwrap(), approved);
    assert_approved_names(session, names);
    assert_absent(session, main, RESTORED);
    assert_name_available(session, main, ORIGINAL);
    let redone = undo.redo(selected).unwrap().current_head;
    assert_restored_names(session, names);
    let redone = undo.redo(redone).unwrap().current_head;
    assert_eq!(redone.selected_commit(), edited.selected_commit());
    assert_eq!(part(session, main, INCOMING).unwrap()[0].value, 3);
    assert_restored_names(session, names);
}

fn assert_approved_names(session: &Session<'_>, names: &ReviewNames) {
    let main = session.branch();
    assert_eq!(part(session, main, INCOMING).unwrap()[0].name, names.born);
    assert_absent(session, main, ORIGINAL);
}

fn assert_restored_names(session: &Session<'_>, names: &ReviewNames) {
    assert_approved_names(session, names);
    assert_eq!(
        part(session, session.branch(), RESTORED).unwrap()[0].name,
        names.retired
    );
}

fn assert_pre_review_names(session: &Session<'_>, branch: Branch, names: &ReviewNames) {
    assert_eq!(
        part(session, branch, ORIGINAL).unwrap()[0].name,
        names.retired
    );
    assert_absent(session, branch, INCOMING);
    assert_name_available(session, branch, INCOMING);
}

fn assert_name_available(session: &Session<'_>, branch: Branch, occurrence: &str) {
    session
        .clone()
        .on_branch(branch)
        .dry_run(EditPart {
            number: "trial".into(),
            change: Change::Birth {
                occurrence: occurrence.into(),
            },
        })
        .unwrap_or_else(|denial| panic!("name {occurrence} must be available: {denial:?}"));
}

fn assert_absent(session: &Session<'_>, branch: Branch, number: &str) {
    match part(session, branch, number) {
        Ok(rows) => assert!(rows.is_empty(), "{number} is visible: {rows:?}"),
        Err(SessionNamingReadDenial::Query(cause)) => {
            assert!(cause.is_not_found(), "reading {number}: {cause:?}");
        }
    }
}

fn checkpoint(home: &Home) {
    let request = SerialRequest::from_memory(
        SerialMemoryBudget::new(Some(64 << 20)),
        CancellationSource::new().token(),
        None,
    );
    home.checkpoint(&ExecutionRequest::serial(&request))
        .unwrap();
}

fn branch(session: &Session<'_>, name: &str) -> Branch {
    session
        .branches()
        .branch(&BranchName::new(name).unwrap())
        .unwrap()
        .unwrap()
        .branch()
}

fn key(value: &str) -> BranchRequestKey {
    BranchRequestKey::new(value).unwrap()
}
