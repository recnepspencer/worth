//! Validate durable root movements against their exact admitted references.
use super::*;
use worth_execution::ExecutionRequest;
use worth_foundational::facade::HomeIncarnation;

impl WorldCheckpointImage {
    pub(in crate::durability) fn resolve_root_adoptions(
        &mut self,
        incarnation: HomeIncarnation,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), Denial> {
        self.served_roots.clear();
        if self.root_adoptions.is_empty() {
            return Ok(());
        }
        let mut current = self
            .branches
            .iter()
            .find_map(|(occurrence, entry)| {
                matches!(entry.record().record, WorldRecord::Branch { .. }).then_some(*occurrence)
            })
            .ok_or(Denial::BranchLineage)?;
        for (position, (record, _)) in &self.root_adoptions {
            request.consult().map_err(|cause| {
                Denial::Medium(crate::durability::WorldDurableMediumDenial::Request(cause))
            })?;
            let WorldRecord::RootAdopted {
                expected,
                selected,
                publishing_incarnation,
            } = &record.record
            else {
                return Err(Denial::WrongJournal);
            };
            if *publishing_incarnation > incarnation {
                return Err(Denial::FutureIncarnation);
            }
            if expected.incarnation != current || selected.incarnation == current {
                return Err(Denial::BranchLineage);
            }
            let destination = self
                .branches
                .get(&selected.incarnation)
                .ok_or(Denial::BranchLineage)?;
            match &destination.record().record {
                WorldRecord::BranchCreated(created)
                    if created.intent.source.commit == expected.commit => {}
                _ => return Err(Denial::BranchLineage),
            }
            for head in [expected, selected] {
                let reference = self
                    .recorded_reference(head)
                    .ok_or(Denial::MissingPredecessor)?;
                if reference.origin_position() >= *position
                    || self
                        .retired_branches
                        .get(&head.incarnation)
                        .is_some_and(|retired| retired.position() < *position)
                {
                    return Err(Denial::BranchLineage);
                }
            }
            current = selected.incarnation;
            self.served_roots.try_reserve(1).map_err(|_| {
                Denial::Medium(crate::durability::WorldDurableMediumDenial::NameAllocation)
            })?;
            self.served_roots.push(current);
        }
        if self.retired_branches.contains_key(&current) {
            return Err(Denial::BranchLineage);
        }
        self.selected_root = Some(current);
        Ok(())
    }
}
