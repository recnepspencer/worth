//! Birth incarnations and reference generations order history that never merges.
//! A merge also waits for the branch it merged, which can be born later.
use super::{WorldCheckpointImage, WorldReadmissionDenial as Denial};
use crate::durability::artifact::WorldRecordedRelationalCreationPlan as Native;
use crate::durability::checkpoint::{WorldBranchImageKey, WorldImageHead};
use std::collections::{BTreeMap, BTreeSet};
use worth_execution::ExecutionRequest;
use worth_foundational::facade::{
    DurableCompositeCommitIdentity, DurableCompositePublicationAttemptIdentity,
    DurableProductBranchIncarnation, DurableProductReferenceGeneration,
};

#[derive(Clone, Copy, Debug)]
pub(crate) enum CollectedWorldHistoryStep {
    BranchCreated(DurableCompositePublicationAttemptIdentity),
    Occurrence(u64),
    BranchRetired(DurableProductBranchIncarnation),
    /// A workspace step, by its Branches journal position.
    Navigated(u64),
}

type StepKey = (
    DurableProductBranchIncarnation,
    DurableProductReferenceGeneration,
    u8,
);

/// What a collected step must follow, beyond its own branch's earlier steps.
struct StepDependencies {
    minted_by: BTreeMap<DurableCompositeCommitIdentity, StepKey>,
    closed_names: BTreeMap<String, Vec<StepKey>>,
}

impl StepDependencies {
    fn of(image: &WorldCheckpointImage) -> Result<Self, Denial> {
        let mut minted_by = BTreeMap::new();
        let mut closed_names: BTreeMap<String, Vec<StepKey>> = BTreeMap::new();
        for (key, step) in &image.collected_steps {
            match step {
                CollectedWorldHistoryStep::BranchCreated(attempt) => {
                    let intent = &image.created[attempt].created().intent;
                    if intent.destination.commit != intent.source.commit {
                        minted_by.insert(intent.destination.commit, *key);
                    }
                }
                CollectedWorldHistoryStep::Occurrence(position) => {
                    let attempt = image.collected_occurrences[position].attempt;
                    let open = image
                        .opens
                        .get(&attempt)
                        .ok_or(Denial::MissingOpenAttempt)?;
                    minted_by.insert(open.commit, *key);
                }
                CollectedWorldHistoryStep::BranchRetired(incarnation) => {
                    let name = image.retired_branches[incarnation].head().branch.name();
                    closed_names.entry(name.to_owned()).or_default().push(*key);
                }
                CollectedWorldHistoryStep::Navigated(_) => {}
            }
        }
        Ok(Self {
            minted_by,
            closed_names,
        })
    }

    fn first_unmet(
        &self,
        image: &WorldCheckpointImage,
        key: StepKey,
        admitted: &BTreeSet<StepKey>,
    ) -> Option<StepKey> {
        let unmet =
            |key: &StepKey| image.collected_steps.contains_key(key) && !admitted.contains(key);
        let (incarnation, generation, _) = key;
        match &image.collected_steps[&key] {
            CollectedWorldHistoryStep::BranchRetired(_) => {
                Some((incarnation, generation, 0)).filter(&unmet)
            }
            CollectedWorldHistoryStep::Occurrence(position) => {
                let attempt = image.collected_occurrences[position].attempt;
                let open = image.opens.get(&attempt)?;
                let previous = (open.expected.incarnation, open.expected.generation, 0);
                let drawn = open
                    .source
                    .and_then(|source| self.minted_by.get(&source.commit).copied());
                [Some(previous), drawn].into_iter().flatten().find(&unmet)
            }
            CollectedWorldHistoryStep::Navigated(position) => {
                let (record, _) = image.navigations.get(position)?;
                let crate::durability::WorldRecord::Navigated(navigation) = &record.record else {
                    return None;
                };
                let expected = &navigation.expected;
                let previous = (expected.incarnation, expected.generation, 0);
                // A redo selects a commit minted later on the same line.
                let selected = self.minted_by.get(&navigation.selected.commit).copied();
                [Some(previous), selected]
                    .into_iter()
                    .flatten()
                    .find(&unmet)
            }
            CollectedWorldHistoryStep::BranchCreated(attempt) => {
                let intent = &image.created[attempt].created().intent;
                let source = (intent.source.incarnation, intent.source.generation, 0);
                // A name is free again only once its earlier branch has closed.
                let closed = self.closed_names.get(intent.destination.branch.name());
                closed
                    .into_iter()
                    .flatten()
                    .copied()
                    .filter(|closure| closure.0 < incarnation)
                    .chain([source])
                    .find(&unmet)
            }
        }
    }
}

impl WorldCheckpointImage {
    pub(super) fn queue_history_step(
        &mut self,
        coordinate: (
            DurableProductBranchIncarnation,
            DurableProductReferenceGeneration,
        ),
        step: CollectedWorldHistoryStep,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), Denial> {
        let step_key = (coordinate.0, coordinate.1, 0);
        if self.references.contains_key(&coordinate) || self.collected_steps.contains_key(&step_key)
        {
            return Err(Denial::DuplicateIdentity);
        }
        super::journal::insert(&mut self.collected_steps, &step_key, &step, request)
    }

    pub(super) fn queue_retirement_step(
        &mut self,
        coordinate: (
            DurableProductBranchIncarnation,
            DurableProductReferenceGeneration,
        ),
        incarnation: DurableProductBranchIncarnation,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), Denial> {
        let step_key = (coordinate.0, coordinate.1, 1);
        if self.collected_steps.contains_key(&step_key) {
            return Err(Denial::DuplicateIdentity);
        }
        super::journal::insert(
            &mut self.collected_steps,
            &step_key,
            &CollectedWorldHistoryStep::BranchRetired(incarnation),
            request,
        )
    }

    pub(in crate::durability) fn resolve_collected_history(
        &mut self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), Denial> {
        let dependencies = StepDependencies::of(self)?;
        let mut admitted = BTreeSet::new();
        let mut waiting = Vec::new();
        for index in 0..self.collected_steps.len() {
            let first = *self
                .collected_steps
                .entry_at(index)
                .expect("retained step")
                .0;
            waiting.push(first);
            while let Some(key) = waiting.last().copied() {
                request.consult().map_err(|cause| {
                    Denial::Medium(crate::durability::WorldDurableMediumDenial::Request(cause))
                })?;
                if admitted.contains(&key) {
                    waiting.pop();
                    continue;
                }
                match dependencies.first_unmet(self, key, &admitted) {
                    // A recorded step never depends on itself.
                    Some(unmet) if waiting.contains(&unmet) => return Err(Denial::BranchLineage),
                    Some(unmet) => waiting.push(unmet),
                    None => {
                        let step = *self.collected_steps.get(&key).expect("collected step");
                        self.admit_collected_step(step, request)?;
                        admitted.insert(key);
                        waiting.pop();
                    }
                }
            }
        }
        self.collected_steps = Default::default();
        self.collected_occurrences = Default::default();
        self.resolve_collected_history_retirements(request)?;
        self.resolve_movement_sources(request)?;
        Ok(())
    }

    fn admit_collected_step(
        &mut self,
        step: CollectedWorldHistoryStep,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), Denial> {
        match step {
            CollectedWorldHistoryStep::BranchCreated(attempt) => {
                self.admit_collected_creation(attempt, request)
            }
            CollectedWorldHistoryStep::Occurrence(position) => {
                let row = self
                    .collected_occurrences
                    .get(&position)
                    .expect("collected occurrence")
                    .clone();
                self.admit_occurrence(
                    row.attempt,
                    row.owners,
                    row.stamp,
                    row.position,
                    row.digest,
                    request,
                )
            }
            CollectedWorldHistoryStep::BranchRetired(incarnation) => {
                self.admit_collected_branch_retirement(incarnation, request)
            }
            CollectedWorldHistoryStep::Navigated(position) => {
                self.admit_navigation(position, request)
            }
        }
    }

    fn admit_collected_creation(
        &mut self,
        attempt: DurableCompositePublicationAttemptIdentity,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), Denial> {
        let recorded = self
            .created
            .get(&attempt)
            .expect("collected creation")
            .clone();
        let created = recorded.created();
        let original = self
            .creations
            .get(&attempt)
            .ok_or(Denial::MissingCreationIntent)?;
        if original.intent() != &created.intent {
            return Err(Denial::ConflictingCreationIntent);
        }
        if self.creation_releases.contains_key(&attempt) {
            return Err(Denial::ConflictingDisposition);
        }
        let source = self
            .recorded_reference(&created.intent.source)
            .ok_or(Denial::MissingPredecessor)?;
        if self
            .retired_branches
            .get(&created.intent.source.incarnation)
            .is_some_and(|closed| {
                closed.is_archived()
                    && closed.position() < recorded.position()
                    && (closed.head() != &created.intent.source
                        || matches!(created.intent.relational, Native::ReuseExact)
                        || created.intent.signal.is_reuse_exact())
            })
        {
            return Err(Denial::BranchLineage);
        }
        if source.origin_position() >= recorded.position() {
            return Err(Denial::BranchLineage);
        }
        if created
            .components
            .signal
            .point()
            .descriptor()
            .owner()
            .home()
            != self.binding.owner().home()
        {
            return Err(Denial::ForeignOwner);
        }
        let key = WorldBranchImageKey::new(
            recorded.record().clone(),
            recorded.position(),
            *recorded.digest(),
        );
        if self
            .branches
            .contains_key(&created.intent.destination.incarnation)
            || self.heads.contains_key(&key)
        {
            return Err(Denial::BranchLineage);
        }
        let reuses = match created.intent.relational {
            Native::ReuseExact => created.intent.signal.is_reuse_exact(),
            Native::ForkExact { .. } => false,
        };
        if reuses {
            if !self
                .history
                .contains_key(&created.intent.destination.commit)
            {
                return Err(Denial::MissingPredecessor);
            }
        } else if self
            .history
            .contains_key(&created.intent.destination.commit)
        {
            return Err(Denial::DuplicateIdentity);
        }
        let head = WorldImageHead::branch(recorded.record().clone(), recorded.position());
        self.remember_reference(&head, request)?;
        super::journal::insert(
            &mut self.branches,
            &created.intent.destination.incarnation,
            &key,
            request,
        )?;
        super::journal::insert(&mut self.heads, &key, &head, request)?;
        if !reuses {
            super::journal::insert(
                &mut self.history,
                &created.intent.destination.commit,
                &head,
                request,
            )?;
        }
        Ok(())
    }
}
