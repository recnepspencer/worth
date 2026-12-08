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

use super::super::RootStateOwner;
use std::collections::VecDeque;

use worth_store_physical_format::DurablePhysicalRootManifest;

use crate::physical_runtime::durability::{CommittedRootDelta, CommittedRootMembers};

use super::super::committed_liveness::CommittedChainLiveness;
use crate::physical_runtime::record_serving::StagedCandidateFrame;

impl RootStateOwner {
    /// Selects the published, pinned and recovery-required roots in write order.
    /// Retains every root while pins are unrestored. The final retained
    /// predecessor is the last written root below the published root, or
    /// the durable root at the start of the chain.
    pub(super) fn written_roots(
        &self,
        chain: &VecDeque<CommittedRootDelta>,
        durable: &DurablePhysicalRootManifest,
    ) -> (
        Vec<DurablePhysicalRootManifest>,
        DurablePhysicalRootManifest,
    ) {
        let published = chain.back().expect("a taken chain is nonempty");
        let first = durable.generation() + 1;
        let last = published.root.generation() - 1;
        let pinned = (first <= last)
            .then(|| self.root_owner.pinned_roots_between(first, last))
            .flatten();
        let unrestored = first <= last && pinned.is_none();
        let written = chain
            .iter()
            .enumerate()
            .filter(|(index, delta)| {
                let retained_by_successor = chain.get(index + 1).is_some_and(|successor| {
                    successor.source_root.generation() == delta.root.generation()
                        && matches!(
                            successor.members,
                            CommittedRootMembers::Recovered {
                                retain_source_root: true,
                                ..
                            }
                        )
                });
                retained_by_successor
                    || matches!(
                        delta.members,
                        CommittedRootMembers::Recovered {
                            retain_history_root: true,
                            ..
                        }
                    )
                    || delta.root.generation() == published.root.generation()
                    || unrestored
                    || pinned
                        .as_ref()
                        .is_some_and(|pinned| pinned.contains(&delta.root.generation()))
            })
            .map(|(_, delta)| delta.root.clone())
            .collect::<Vec<_>>();
        let retained = written.iter().rev().nth(1).unwrap_or(durable).clone();
        (written, retained)
    }
    /// Keeps the `superseded` frames a registered intermediate root of
    /// `chain` reaches and discards the others. Every frame is kept when a
    /// registered root is not a root of the chain or a staged block does not
    /// decode.
    pub(in super::super::super) fn retain_intermediate_reader_frames(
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
