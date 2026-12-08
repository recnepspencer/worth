//! A workspace step readmits as the same reference at its next generation,
//! selecting a commit the journal already holds on that reference's own
//! first-parent line. No commit is minted.
use super::{CollectedWorldHistoryStep, WorldCheckpointImage, WorldReadmissionDenial as Denial};
use crate::durability::checkpoint::{WorldBranchImageKey, WorldImageHead};
use crate::durability::{DecodedWorldRecord, WorldRecord};
use std::sync::Arc;
use worth_execution::ExecutionRequest;

impl WorldCheckpointImage {
    pub(in crate::durability) fn collect_navigation(
        &mut self,
        record: Arc<DecodedWorldRecord>,
        position: u64,
        digest: [u8; 32],
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), Denial> {
        let WorldRecord::Navigated(navigation) = &record.record else {
            return Err(Denial::WrongJournal);
        };
        if navigation.publishing_incarnation > self.binding.incarnation() {
            return Err(Denial::FutureIncarnation);
        }
        if self.navigations.contains_key(&position) {
            return Err(Denial::DuplicateIdentity);
        }
        let coordinate = (
            navigation.selected.incarnation,
            navigation.selected.generation,
        );
        super::journal::insert(
            &mut self.navigations,
            &position,
            &(record.clone(), digest),
            request,
        )?;
        self.queue_history_step(
            coordinate,
            CollectedWorldHistoryStep::Navigated(position),
            request,
        )
    }

    /// The step leaves exactly the reference's current head, for a commit on
    /// its first-parent line in either direction.
    pub(super) fn admit_navigation(
        &mut self,
        position: u64,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), Denial> {
        let (record, digest) = self
            .navigations
            .get(&position)
            .expect("collected navigation")
            .clone();
        let WorldRecord::Navigated(navigation) = &record.record else {
            unreachable!("only a navigation is collected as one")
        };
        let (expected, selected) = (&navigation.expected, &navigation.selected);
        if self
            .retired_branches
            .get(&expected.incarnation)
            .is_some_and(|closed| closed.head().generation <= expected.generation)
        {
            return Err(Denial::BranchLineage);
        }
        let key = WorldBranchImageKey::new(record.clone(), position, digest);
        let current = self.heads.get(&key).ok_or(Denial::MissingPredecessor)?;
        if !current.matches(expected) {
            return Err(Denial::BranchLineage);
        }
        let origin = current.origin_position();
        let target = self
            .history
            .get(&selected.commit)
            .ok_or(Denial::MissingPredecessor)?;
        if target.commit_generation() != selected.commit_generation {
            return Err(Denial::BranchLineage);
        }
        let in_line = match (navigation.move_kind(), &navigation.group_label) {
            (worth_proof::ReferenceMoveKind::Merge, _) => {
                target.merged_source().is_some()
                    && self.descends_by_first_parent(selected.commit, expected.commit, request)?
            }
            (_, Some(_)) => {
                self.descends_by_first_parent(selected.commit, expected.commit, request)?
            }
            _ => {
                self.descends_by_first_parent(expected.commit, selected.commit, request)?
                    || self.descends_by_first_parent(selected.commit, expected.commit, request)?
            }
        };
        if !in_line {
            return Err(Denial::BranchLineage);
        }
        let successor = WorldImageHead::navigated(record.clone(), origin, position);
        self.remember_reference(&successor, request)?;
        super::journal::insert(&mut self.heads, &key, &successor, request)
    }
}
