//! Original performed branch transitions share the exact chronology fold.
use super::*;
use worth_relational_contracts::internal_port as contracts;
impl Fold {
    pub(super) fn transition(
        &mut self,
        main: &BranchId,
        entry: &TransitionOriginalRecord,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), Refusal> {
        if let Transition::RetainedFork {
            target,
            source,
            source_generation,
            source_truth_version,
            source_head,
        } = &entry.transition
        {
            // The source must still be live; the forked head is the exact
            // historical observation the source held at the recorded axes.
            let current = self.current.get(source).ok_or(Refusal::Malformed)?;
            if self.current.get(target).is_some()
                || current.removed
                || current.lifecycle != Lifecycle::Live
            {
                return Err(Refusal::Malformed);
            }
            let key = ObservationKey::live(
                source,
                *source_generation,
                *source_truth_version,
                contracts::history::data::coordinates::CommitId(source_head.selected_commit_id()),
            );
            let mut state = self
                .observations
                .get(&key)
                .cloned()
                .ok_or(Refusal::Malformed)?;
            if !state.matches_basis(source_head) || state.schema != entry.schema {
                return Err(Refusal::Malformed);
            }
            state.generation = worth_foundational::FoundationalBranchReferenceGeneration::initial();
            state.truth = contracts::branch::version::RelationalBranchVersion::initial();
            state.lifecycle = Lifecycle::Live;
            state.removed = false;
            state.fork_origin = Some((source.clone(), source_head.selected_commit_id()));
            return self.record(target, state, request);
        }
        if let Transition::Fork {
            target,
            source,
            source_generation,
            source_truth_version,
            source_head,
        } = &entry.transition
        {
            let mut state = self
                .current
                .get(source)
                .cloned()
                .ok_or(Refusal::Malformed)?;
            if self.current.get(target).is_some()
                || state.removed
                || state.lifecycle != Lifecycle::Live
                || state.generation != *source_generation
                || state.truth != *source_truth_version
                || !state.matches_basis(source_head)
                || state.schema != entry.schema
            {
                return Err(Refusal::Malformed);
            }
            state.generation = worth_foundational::FoundationalBranchReferenceGeneration::initial();
            state.truth = contracts::branch::version::RelationalBranchVersion::initial();
            state.fork_origin = Some((source.clone(), source_head.selected_commit_id()));
            return self.record(target, state, request);
        }
        if let Transition::Navigate {
            branch,
            prior_generation,
            prior_truth_version,
            head,
        } = &entry.transition
        {
            return self.navigate(
                branch,
                *prior_generation,
                *prior_truth_version,
                head,
                request,
            );
        }
        let branch = entry.transition.branch();
        let mut state = self
            .current
            .get(branch)
            .cloned()
            .ok_or(Refusal::Malformed)?;
        let (generation, truth) = match &entry.transition {
            Transition::Archive {
                prior_generation,
                prior_truth_version,
                ..
            }
            | Transition::DeletionRequested {
                prior_generation,
                prior_truth_version,
                ..
            }
            | Transition::Delete {
                prior_generation,
                prior_truth_version,
                ..
            } => (*prior_generation, *prior_truth_version),
            Transition::Fork { .. }
            | Transition::RetainedFork { .. }
            | Transition::Navigate { .. } => {
                unreachable!("fork and navigation are handled above")
            }
        };
        if state.removed
            || state.generation != generation
            || state.truth != truth
            || state.schema != entry.schema
        {
            return Err(Refusal::Malformed);
        }
        match &entry.transition {
            Transition::Archive { .. } => {
                if state.lifecycle != Lifecycle::Live {
                    return Err(Refusal::Malformed);
                }
                state.generation = state
                    .generation
                    .checked_advance()
                    .map_err(|_| Refusal::Malformed)?;
                state.lifecycle = Lifecycle::Archived;
            }
            Transition::DeletionRequested { .. } => {
                if branch == main {
                    return Err(Refusal::Malformed);
                }
                state.lifecycle = Lifecycle::Deleting;
            }
            Transition::Delete { head_commit, .. } => {
                if branch == main
                    || state.commit.as_deref().map(|index| index.commit.commit_id) != *head_commit
                {
                    return Err(Refusal::Malformed);
                }
                state.lifecycle = Lifecycle::Deleting;
                state.removed = true;
            }
            Transition::Fork { .. }
            | Transition::RetainedFork { .. }
            | Transition::Navigate { .. } => {
                unreachable!("fork and navigation are handled above")
            }
        }
        self.record(branch, state, request)
    }

    /// A navigated live branch selects the exact axes of an already-retained
    /// canonical commit, one generation and truth version past its own.
    fn navigate(
        &mut self,
        branch: &BranchId,
        prior_generation: worth_foundational::FoundationalBranchReferenceGeneration,
        prior_truth_version: contracts::branch::version::RelationalBranchVersion,
        head: &contracts::branch::target::RelationalBranchTarget,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), Refusal> {
        let current = self.current.get(branch).ok_or(Refusal::Malformed)?;
        if current.removed
            || current.lifecycle != Lifecycle::Live
            || current.generation != prior_generation
            || current.truth != prior_truth_version
        {
            return Err(Refusal::Malformed);
        }
        let commit = contracts::history::data::coordinates::CommitId(head.selected_commit_id());
        let target = self.canonical.get(&commit).ok_or(Refusal::Malformed)?;
        if !target.matches_basis(head) {
            return Err(Refusal::Malformed);
        }
        let mut state = current.clone();
        state.commit = target.commit.clone();
        state.schema = target.schema;
        state.generation = prior_generation
            .checked_advance()
            .map_err(|_| Refusal::Malformed)?;
        state.truth = prior_truth_version
            .checked_advance()
            .ok_or(Refusal::Malformed)?;
        self.record(branch, state, request)
    }
}
