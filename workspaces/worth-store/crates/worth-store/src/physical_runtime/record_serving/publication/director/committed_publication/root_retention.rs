use std::collections::VecDeque;

use worth_store_physical_format::DurablePhysicalRootManifest;

use super::RecordPublicationDirector;
use crate::physical_runtime::durability::{CommittedRootDelta, CommittedRootMembers};

impl RecordPublicationDirector {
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
}
