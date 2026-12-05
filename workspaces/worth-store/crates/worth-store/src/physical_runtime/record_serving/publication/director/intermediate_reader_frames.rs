//! Which superseded frames of a collapsed committed chain its intermediate
//! root readers still reach.
//!
//! A superseded frame is one no written root reaches. A reader registered
//! at an intermediate root reads exactly what the liveness walk from that
//! root reaches: the same walk that decides what checkpoint writes for the
//! published root or a durably pinned one. Only those frames stay resident
//! for the reader; the rest of the chain's superseded frames are discarded
//! at the collapse.
//!
//! The walk runs over the superseded frames alone. A staged block a written
//! root reaches was written with every staged block below it, so the walk
//! from a reader's root stops there without missing a superseded frame, as
//! it stops at a block that predates the chain.

use std::collections::VecDeque;

use super::committed_liveness::CommittedChainLiveness;
use super::RecordPublicationDirector;
use crate::physical_runtime::durability::CommittedRootDelta;
use crate::physical_runtime::record_serving::StagedCandidateFrame;

impl RecordPublicationDirector {
    /// Keeps the `superseded` frames a registered intermediate root of
    /// `chain` reaches and discards the others. Every frame is kept when a
    /// registered root is not a root of the chain or a staged block does not
    /// decode.
    pub(super) fn retain_intermediate_reader_frames(
        &self,
        chain: &VecDeque<CommittedRootDelta>,
        superseded: Vec<StagedCandidateFrame>,
    ) -> Vec<StagedCandidateFrame> {
        let (Some(oldest), Some(published)) = (chain.front(), chain.back()) else {
            return superseded;
        };
        // The published root is written; the intermediate roots lie strictly
        // between it and the durable root. Without one the caller's hold
        // discards every superseded frame.
        let first = oldest.source_root.generation().saturating_add(1);
        let Some(last) = (published.root.generation().checked_sub(1)).filter(|last| first <= *last)
        else {
            return superseded;
        };
        let registered = self.root_owner.registered_roots_between(first, last);
        let Some(readers) = registered
            .iter()
            .map(|generation| {
                chain
                    .iter()
                    .find(|delta| delta.root.generation() == *generation)
                    .map(|delta| delta.root.clone())
            })
            .collect::<Option<Vec<_>>>()
        else {
            return superseded;
        };
        let Some(reach) = CommittedChainLiveness::of(&readers, superseded.iter()) else {
            return superseded;
        };
        let (reached, unreached) = superseded
            .into_iter()
            .partition::<Vec<_>, _>(|frame| reach.keeps(frame.artifact()));
        unreached
            .into_iter()
            .for_each(StagedCandidateFrame::discard);
        reached
    }
}
