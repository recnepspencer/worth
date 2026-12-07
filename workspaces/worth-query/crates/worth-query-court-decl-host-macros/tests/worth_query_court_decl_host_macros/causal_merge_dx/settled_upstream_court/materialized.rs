//! A Directory review keeps its inspected candidate and the decision bound to it.
use super::*;
use worth_execution::{CancellationSource, ExecutionRequest, SerialMemoryBudget, SerialRequest};
use worth_query_host::facade::branches::{BranchDenial, MergeProposal, ResumedReview};

fn key(name: &str) -> BranchRequestKey {
    BranchRequestKey::new(name).unwrap()
}

fn propose(session: &Session<'_>, side: Branch) -> MergeProposal<PartSchema> {
    let branches = session.branches();
    let target = session.branch();
    let at = branches.observe(target).unwrap().revision();
    let ProposeOutcome::Proposed(proposal) = branches
        .propose_merge(target, at, side, key("propose"))
        .unwrap()
    else {
        panic!("independent changes propose");
    };
    proposal
}

fn checkpoint(workshop: &Workshop) {
    let request = SerialRequest::from_memory(
        SerialMemoryBudget::new(Some(64 << 20)),
        CancellationSource::new().token(),
        None,
    );
    workshop
        .home
        .checkpoint(&ExecutionRequest::serial(&request))
        .unwrap();
}

#[test]
fn reopened_review_publishes_the_inspected_commit_and_retires_its_branch() {
    let _gauges = GaugeSettlement::enable();
    let path = temp_home("materialized-review");
    let trace = Trace::default();
    let workshop = open(Some(&path), &trace, None);
    let session = workshop.session();
    seed(&session);
    let target = session.branch();
    let side = cut(&session, target, "review-source");
    edit_leaf(&session.clone().on_branch(side), 7);
    session.run(Deepen { part: 2, depth: 4 }).unwrap();
    let branches = session.branches();
    branches
        .set_protection(
            target,
            worth_query_host::facade::branches::BranchProtection::default()
                .require_bound_review_packet(),
        )
        .unwrap();
    let proposal = propose(&session, side);
    let id = proposal.id();
    let authored = branches.review_packet(id).unwrap();
    assert_eq!(authored.heads().review_branch_head, None);
    let portable = branches.export_review_archive(id).unwrap();
    let candidate = branches.materialize_review(id).unwrap();
    assert_areas(&session.clone().on_branch(candidate.branch()), [33, 35, 21]);
    assert_areas(&session, [8, 8, 6]);
    let packet = branches.review_packet(id).unwrap();
    let ordinal = candidate.review_branch_head.ordinal();
    assert_eq!(
        packet.heads().review_branch_head,
        Some(candidate.review_branch_head)
    );
    assert_eq!(packet.changes(), authored.changes());
    assert_ne!(packet.digest(), authored.digest());
    assert_eq!(branches.materialize_review(id).unwrap(), candidate);
    let archive = branches.export_review_archive(id).unwrap();
    assert_eq!(archive, portable);
    checkpoint(&workshop);
    drop(session);
    workshop.close();

    let reopened = open(Some(&path), &trace, None);
    let session = reopened.session();
    let branches = session.branches();
    let target = session.branch();
    let at = branches.observe(target).unwrap().revision();
    let ResumedReview::Proposed(proposal) = branches.resume_review(id).unwrap() else {
        panic!("the proposal remains open for approval");
    };
    let candidate = branches.materialize_review(id).unwrap();
    assert_eq!(candidate.review_branch_head.ordinal(), ordinal);
    assert_areas(&session.clone().on_branch(candidate.branch()), [33, 35, 21]);
    let read = branches.review_packet(id).unwrap();
    assert_eq!(
        read.heads().review_branch_head,
        Some(candidate.review_branch_head)
    );
    assert_eq!(read.canonical_bytes(), packet.canonical_bytes());
    assert_eq!(read.digest(), packet.digest());
    assert!(matches!(
        branches.approve_merge(target, &proposal, authored.digest(), at, key("old-digest")),
        Err(BranchDenial::StaleReview)
    ));

    trace.lock().unwrap().clear();
    let inspected = branches.disclose_head(candidate.branch()).unwrap();
    let approved = branches
        .approve_merge(target, &proposal, read.digest(), at, key("approve"))
        .unwrap();
    assert_eq!(approved.settled_revision().get(), at.get() + 1);
    assert_eq!(approved.settled_commit(), Some(&inspected));
    assert!(trace.lock().unwrap().is_empty());
    let provenance = branches
        .commit_provenance(target, &candidate.review_branch_head)
        .unwrap()
        .unwrap();
    assert_eq!(
        provenance.kind,
        worth_query_host::facade::branches::CommitProvenanceKind::Merge
    );
    assert_eq!(provenance.origin, read.heads().source_head);
    assert_areas(&session, [33, 35, 21]);
    assert!(branches.observe(candidate.branch()).is_err());
    drop(session);
    reopened.close();

    let reopened = open(Some(&path), &trace, None);
    let session = reopened.session();
    assert_eq!(
        session.branches().disclose_head(session.branch()).unwrap(),
        inspected
    );
    assert_areas(&session, [33, 35, 21]);
    drop(session);
    reopened.close();
    std::fs::remove_dir_all(path).unwrap();
}

#[test]
fn drift_in_either_head_or_the_candidate_refuses_approval_and_cancel_retires_it() {
    let _gauges = GaugeSettlement::enable();
    for moved in ["source", "target", "candidate"] {
        let path = temp_home("materialized-drift");
        let workshop = open(Some(&path), &Trace::default(), None);
        let session = workshop.session();
        seed(&session);
        let target = session.branch();
        let side = cut(&session, target, "review-source");
        edit_leaf(&session.clone().on_branch(side), 7);
        let branches = session.branches();
        let proposal = propose(&session, side);
        let review = proposal.id();
        let candidate = branches.materialize_review(review).unwrap();
        let digest = branches.review_packet(review).unwrap().digest();
        let at = branches.observe(target).unwrap().revision();
        let branch = match moved {
            "source" => side,
            "target" => target,
            _ => candidate.branch(),
        };
        edit_leaf(&session.clone().on_branch(branch), 9);
        let refused = branches
            .approve_merge(target, &proposal, digest, at, key("approve"))
            .unwrap_err();
        assert!(
            match moved {
                "source" => matches!(refused, BranchDenial::SourceMoved),
                "target" => matches!(refused, BranchDenial::ReviewedTargetMoved { .. }),
                _ => matches!(refused, BranchDenial::StaleReview),
            },
            "{refused:?}"
        );
        let ResumedReview::Proposed(resumed) = branches.resume_review(review).unwrap() else {
            panic!("the refusal leaves the review proposed");
        };
        resumed
            .cancel(&session)
            .map_err(|(_, denial)| denial)
            .unwrap();
        assert!(branches.observe(candidate.branch()).is_err());
        assert!(branches
            .resolve_ref(&RefSpec::Commit(candidate.review_branch_head))
            .is_err());
        assert!(matches!(
            branches.resume_review(review),
            Ok(ResumedReview::Cancelled)
        ));
        drop(session);
        workshop.close();
        std::fs::remove_dir_all(path).unwrap();
    }
}

#[test]
fn a_stale_open_handle_cannot_change_a_materialized_review() {
    use worth_query_host::facade::branches::MergeConflict;

    let _gauges = GaugeSettlement::enable();
    let path = temp_home("materialized-choice");
    let workshop = open(Some(&path), &Trace::default(), None);
    let session = workshop.session();
    seed(&session);
    let target = session.branch();
    let side = cut(&session, target, "review-source");
    edit_leaf(&session.clone().on_branch(side), 7);
    edit_leaf(&session, 5);
    let branches = session.branches();
    let at = branches.observe(target).unwrap().revision();
    let ProposeOutcome::Conflicted(mut open) = branches
        .propose_merge(target, at, side, key("conflicted"))
        .unwrap()
    else {
        panic!("both sides changed the same field");
    };
    let ResumedReview::Open(mut stale) = branches.resume_review(open.id()).unwrap() else {
        panic!("the same unresolved review resumes");
    };
    let Some(MergeConflict::Value(source)) = open.next_unresolved(&session).unwrap() else {
        panic!("the field requires a choice");
    };
    let Some(MergeConflict::Value(target_choice)) = stale.next_unresolved(&session).unwrap() else {
        panic!("the other handle sees the same conflict");
    };
    open.resolve_field(&session, source.take_source().unwrap())
        .unwrap();
    let proposal = open.seal_and_submit(&session).unwrap();
    let unbound = branches.review_packet(proposal.id()).unwrap().digest();
    branches.materialize_review(proposal.id()).unwrap();
    assert!(matches!(
        stale.resolve_field(&session, target_choice.take_target().unwrap()),
        Err(BranchDenial::ReviewRevisionMoved { .. })
    ));
    assert!(matches!(
        branches.approve_merge(target, &proposal, unbound, at, key("unbound")),
        Err(BranchDenial::StaleReview)
    ));
    let packet = branches.review_packet(proposal.id()).unwrap();
    assert_eq!(packet.resolved_conflicts().len(), 1);
    branches
        .approve_merge(target, &proposal, packet.digest(), at, key("bound"))
        .unwrap();
    assert_eq!(part(&session, 3).width, 7);
    drop(session);
    workshop.close();
    std::fs::remove_dir_all(path).unwrap();
}

mod preserving;
pub(in crate::causal_merge_dx) mod readers;
