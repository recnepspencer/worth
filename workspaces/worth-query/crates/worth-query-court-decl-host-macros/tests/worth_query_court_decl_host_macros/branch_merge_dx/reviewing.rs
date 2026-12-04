//! What review courts share: proposing, sealing and approving a merge.
use worth_query_host::facade::branches::{
    BranchRequestKey, MergeProposal, MergeSession, Open, ProductRevision, ProposeOutcome,
    ResumedReview, ReviewDigest,
};

use super::*;

pub(crate) fn key(text: &str) -> BranchRequestKey {
    BranchRequestKey::new(text).expect("a request key")
}

pub(super) fn retitle(title: &str) -> Edit {
    Edit::Retitle(title.to_owned())
}

/// Both branches retitle the bolt, so a merge of them conflicts on its title.
pub(super) fn retitled_apart(room: &Stockroom) -> Branch {
    let side = room.cut(room.main(), "side");
    room.edit(side, "bolt", retitle("side bolt"));
    room.edit(room.main(), "bolt", retitle("main bolt"));
    side
}

pub(crate) fn head(room: &Stockroom, branch: Branch) -> ProductRevision {
    room.session()
        .branches()
        .observe(branch)
        .expect("the head")
        .revision()
}

pub(crate) fn propose(
    room: &Stockroom,
    into: Branch,
    from: Branch,
    request: &str,
) -> ProposeOutcome<StockSchema> {
    room.session()
        .branches()
        .propose_merge(into, head(room, into), from, key(request))
        .expect("the merge is proposed")
}

pub(crate) fn conflicted(outcome: ProposeOutcome<StockSchema>) -> MergeSession<StockSchema, Open> {
    match outcome {
        ProposeOutcome::Conflicted(session) => session,
        _ => panic!("the proposal conflicts"),
    }
}

pub(super) fn proposed(outcome: ProposeOutcome<StockSchema>) -> MergeProposal<StockSchema> {
    match outcome {
        ProposeOutcome::Proposed(proposal) => proposal,
        _ => panic!("the proposal is clean"),
    }
}

/// Resolve every conflict of `session` by the source's side, seal it, submit it.
pub(super) fn resolved_by_source(
    room: &Stockroom,
    mut session: MergeSession<StockSchema, Open>,
) -> MergeProposal<StockSchema> {
    let agent = room.session();
    while let Some(conflict) = session.next_unresolved(&agent).expect("a conflict reads") {
        let side = conflict.take_source().expect("a field takes a side");
        session
            .resolve_field(&agent, side)
            .expect("the side is recorded");
    }
    let sealed = session
        .seal(&agent)
        .map_err(|(_, denial)| denial)
        .expect("sealed");
    sealed
        .submit_proposal(&agent)
        .map_err(|(_, denial)| denial)
        .expect("submitted")
}

pub(super) fn digest(room: &Stockroom, proposal: &MergeProposal<StockSchema>) -> ReviewDigest {
    room.session()
        .branches()
        .review_packet(proposal.id())
        .expect("the packet is made again")
        .digest()
}

pub(super) fn approve(
    room: &Stockroom,
    proposal: &MergeProposal<StockSchema>,
    reviewed: ReviewDigest,
    at: ProductRevision,
    request: &str,
) -> Result<ProductRevision, BranchDenial> {
    room.session()
        .branches()
        .approve_merge(room.main(), proposal, reviewed, at, key(request))
        .map(|approved| approved.settled_revision())
}

pub(super) fn resumed(
    room: &Stockroom,
    proposal: &MergeProposal<StockSchema>,
) -> ResumedReview<StockSchema> {
    room.session()
        .branches()
        .resume_review(proposal.id())
        .expect("the review resumes")
}
