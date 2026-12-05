//! The original protected Home cut admits intents, their chain and reservations.
use super::{intent, ApplicationHomeTransitionIntentDenial as Denial, HomeProgramTransitionIntent};
use crate::checkpoint::SelectedHomeSource;
use worth_execution::{ExecutionArray, ExecutionRequest, ExecutionRequestArrayBuilder};
use worth_foundational::facade::{ApplicationHomeBinding, HomeIdentity};
use worth_store::physical_runtime::*;
use worth_store_ordered_journal::facade::OrderedJournalName;

pub(crate) struct ReadmittedHomeProgramTransitions {
    intents: ExecutionArray<ReadmittedHomeProgramTransition>,
    attempt_frontier: Option<u64>,
}
struct ReadmittedHomeProgramTransition {
    intent: HomeProgramTransitionIntent,
    _entry: OrderedJournalEntry,
}
impl ReadmittedHomeProgramTransitions {
    pub(super) fn acknowledged_signal_overlays(
        &self,
        binding: &ApplicationHomeBinding,
        just_settled: bool,
    ) -> Result<
        impl Iterator<Item = worth_signal::facade::durability::SignalOverlayBasis> + '_,
        Denial,
    > {
        let pending = !just_settled && self.pending(binding)?.is_some();
        let count = self.intents.elements().len() - usize::from(pending);
        Ok(self.intents.elements()[..count]
            .iter()
            .filter_map(|row| row.intent.predecessor_signal_overlay()))
    }

    pub(crate) fn acknowledged_target(
        &self,
        binding: &ApplicationHomeBinding,
    ) -> Result<Option<worth_foundational::facade::HomeProgramTransitionTargetMeaning>, Denial>
    {
        let count = self.intents.elements().len() - usize::from(self.pending(binding)?.is_some());
        Ok(count
            .checked_sub(1)
            .map(|last| self.intents.elements()[last].intent.plan().target_meaning()))
    }

    pub(crate) fn installation_binding(
        &self,
        current: &ApplicationHomeBinding,
    ) -> Result<Option<worth_foundational::facade::HomeProgramTransitionInstallationBinding>, Denial>
    {
        let Some(target) = self.acknowledged_target(current)? else {
            return Ok(None);
        };
        Ok(Some(
            worth_foundational::facade::HomeProgramTransitionInstallationBinding::from_recorded(
                self.initial_binding_or(current),
                current,
                target,
            ),
        ))
    }

    pub(crate) fn initial_binding_or<'a>(
        &'a self,
        fallback: &'a ApplicationHomeBinding,
    ) -> &'a ApplicationHomeBinding {
        self.intents
            .elements()
            .first()
            .map_or(fallback, |first| first.intent.predecessor())
    }

    pub(crate) fn completed_binding(&self, binding: &ApplicationHomeBinding) -> bool {
        self.intents
            .elements()
            .last()
            .is_some_and(|last| last.intent.successor() == binding)
    }

    pub(crate) fn program_lineage(
        &self,
        binding: &ApplicationHomeBinding,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<Option<std::sync::Arc<worth_runtime_world::facade::WorldHomeProgramLineage>>, Denial>
    {
        let count = self.intents.elements().len() - usize::from(self.pending(binding)?.is_some());
        let rows = &self.intents.elements()[..count];
        let Some(first) = rows.first() else {
            return Ok(None);
        };
        let initial = first.intent.predecessor().selected().revision();
        let current = binding.selected().revision();
        let owner = first.intent.plan().predecessor().branch().owner();
        let boundaries = rows.iter().map(|row| {
            worth_foundational::facade::HomeProgramRevisionBoundary::from_recorded(
                row.intent.predecessor().selected().revision(),
                row.intent.successor().selected().revision(),
                row.intent
                    .assignments()
                    .last()
                    .expect("decoded nonempty original plan")
                    .attempt(),
            )
        });
        let step_count = rows
            .iter()
            .try_fold(0usize, |sum, row| {
                sum.checked_add(row.intent.assignments().len())
            })
            .ok_or(Denial::SizeLimit)?;
        let bytes = step_count
            .checked_mul(256)
            .and_then(|n| u64::try_from(n).ok())
            .ok_or(Denial::SizeLimit)?;
        let _names = request
            .reserve_retained_memory(bytes)
            .map_err(Denial::Execution)?;
        let mut steps = ExecutionRequestArrayBuilder::allocate(*request, step_count)
            .map_err(Denial::Backing)?;
        for row in rows {
            for step in row.intent.program_steps() {
                steps.push(step).map_err(Denial::Backing)?;
            }
        }
        let steps = steps.seal().map_err(Denial::Backing)?;
        worth_runtime_world::facade::WorldHomeProgramLineage::from_recorded(
            owner,
            initial,
            current,
            boundaries,
            steps.elements().iter().cloned(),
            request,
        )
        .map(Some)
        .map_err(Denial::WorldLineage)
    }

    pub(crate) fn read(
        serving: &ServingPhysicalRuntime,
        source: &SelectedHomeSource,
        home: HomeIdentity,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<Self, Denial> {
        request.consult().map_err(Denial::Execution)?;
        let name = OrderedJournalName::new("home.transitions").expect("closed Home journal");
        let head = source
            .journal_head(serving, name, request)
            .map_err(Denial::ReadSource)?;
        let count = usize::try_from(head).map_err(|_| Denial::SizeLimit)?;
        let mut admitted =
            ExecutionRequestArrayBuilder::allocate(*request, count).map_err(Denial::Backing)?;
        let expected_owner =
            crate::world_section::UnclaimedWorldSlot::owner_identity_for_home(home);
        let mut owner = None;
        let mut last_assignment = None;
        for position in 1..=head {
            request.consult().map_err(Denial::Execution)?;
            let (entry, bytes) = source
                .journal_payload(serving, name, position, request)
                .map_err(Denial::ReadSource)?;
            if entry.position() != position || entry.payload_bytes() != bytes.len() as u64 {
                return Err(Denial::SourceMismatch);
            }
            let intent = intent::decode(&bytes, home, position, None, request)?;
            if admitted.elements().last().is_some_and(
                |previous: &ReadmittedHomeProgramTransition| {
                    previous.intent.successor() != intent.predecessor()
                },
            ) {
                return Err(Denial::BindingLineage);
            }
            let current_owner = intent.plan().predecessor().branch().owner();
            if current_owner != expected_owner || owner.is_some_and(|owner| owner != current_owner)
            {
                return Err(Denial::ForeignWorld);
            }
            owner = Some(current_owner);
            for assignment in intent.assignments() {
                if last_assignment
                    .is_some_and(|previous| assignment.attempt().ordinal() <= previous)
                {
                    return Err(Denial::ReservationOverlap);
                }
                last_assignment = Some(assignment.attempt().ordinal());
            }
            admitted
                .push(ReadmittedHomeProgramTransition {
                    intent,
                    _entry: entry,
                })
                .map_err(Denial::Backing)?;
        }
        // A selected cut is not permission to ignore an unresolved successor.
        if let Some(next) = head.checked_add(1) {
            let journal = serving.ordered_journal(name).map_err(Denial::Journal)?;
            match journal.resolve(next, [0; 32]).map_err(Denial::Read)? {
                OrderedJournalResolution::NotCommitted { head: actual } if actual == head => {}
                OrderedJournalResolution::Unresolved => return Err(Denial::JournalUnresolved),
                OrderedJournalResolution::NotCommitted { .. }
                | OrderedJournalResolution::Committed(_)
                | OrderedJournalResolution::Conflict(_) => {
                    return Err(Denial::JournalSourceChanged)
                }
            }
        }
        Ok(Self {
            intents: admitted.seal().map_err(Denial::Backing)?,
            attempt_frontier: last_assignment
                .map(|last| last.checked_add(1).ok_or(Denial::ReservationExhausted))
                .transpose()?,
        })
    }

    pub(crate) fn pending(
        &self,
        binding: &ApplicationHomeBinding,
    ) -> Result<Option<&HomeProgramTransitionIntent>, Denial> {
        let Some(last) = self.intents.elements().last() else {
            return Ok(None);
        };
        if last.intent.successor() == binding {
            return Ok(None);
        }
        if last.intent.predecessor() == binding {
            return Ok(Some(&last.intent));
        }
        Err(Denial::BindingLineage)
    }
    pub(crate) fn require_successor(
        &self,
        binding: &ApplicationHomeBinding,
        successor: &ApplicationHomeBinding,
    ) -> Result<(), Denial> {
        if let Some(pending) = self.pending(binding)?
            && pending.successor() != successor
        {
            return Err(Denial::TransitionPending);
        }
        Ok(())
    }
    pub(crate) fn reserved_attempt_frontier(&self) -> Option<u64> {
        self.attempt_frontier
    }

    pub(crate) fn readmit_recorded_successor(
        &self,
        recorded: &[u8],
        requested: &ApplicationHomeBinding,
    ) -> Result<Option<worth_foundational::facade::HomeProgramTransitionSchemaDigest>, Denial> {
        let Some(last) = self.intents.elements().last() else {
            return Ok(None);
        };
        if crate::descriptor::binding::describes(recorded, last.intent.successor())
            .map_err(Denial::Binding)?
        {
            return Ok(Some(last.intent.plan().target_meaning().schema()));
        }
        if !crate::descriptor::binding::describes(recorded, last.intent.predecessor())
            .map_err(Denial::Binding)?
        {
            return Err(Denial::BindingLineage);
        }
        if requested != last.intent.successor() {
            return Err(Denial::TransitionPending);
        }
        Ok(self
            .intents
            .elements()
            .iter()
            .rev()
            .nth(1)
            .map(|previous| previous.intent.plan().target_meaning().schema()))
    }
}

/// Whether the author plans on the current head or recomputes a recorded
/// pending intent on its original planning root.
pub(crate) enum HomeTransitionPlanningOrigin {
    Fresh,
    Resume,
}

pub(crate) enum HomeTransitionAdmission {
    Current {
        history: ReadmittedHomeProgramTransitions,
    },
    Requested {
        history: ReadmittedHomeProgramTransitions,
        successor: ApplicationHomeBinding,
    },
}

impl HomeTransitionAdmission {
    pub(crate) fn require_resumed_plan(
        &self,
        current: &ApplicationHomeBinding,
        digest: worth_foundational::facade::HomeProgramTransitionPlanDigest,
        steps: u32,
        target: worth_foundational::facade::HomeProgramTransitionTargetMeaning,
        bodies: &[worth_foundational::facade::HomeProgramTransitionBodyDigest],
    ) -> Result<&HomeProgramTransitionIntent, Denial> {
        match self {
            Self::Current { history: _ } => Err(Denial::TransitionNotRequested),
            Self::Requested { history, successor } => {
                let intent = history
                    .pending(current)?
                    .ok_or(Denial::IntentNotCommitted)?;
                intent.require_plan(successor, digest, steps, target, bodies)?;
                Ok(intent)
            }
        }
    }

    pub(crate) fn history(&self) -> &ReadmittedHomeProgramTransitions {
        match self {
            Self::Current { history }
            | Self::Requested {
                history,
                successor: _,
            } => history,
        }
    }
    pub(crate) fn planning_origin(
        &self,
        current: &ApplicationHomeBinding,
    ) -> Result<HomeTransitionPlanningOrigin, Denial> {
        match self {
            Self::Current { history: _ } => Err(Denial::TransitionNotRequested),
            Self::Requested {
                history,
                successor: _,
            } => Ok(match history.pending(current)? {
                Some(_) => HomeTransitionPlanningOrigin::Resume,
                None => HomeTransitionPlanningOrigin::Fresh,
            }),
        }
    }
    pub(crate) fn require_fresh_plan(
        &self,
        current: &ApplicationHomeBinding,
    ) -> Result<(), Denial> {
        match self {
            Self::Current { history: _ } => Err(Denial::TransitionNotRequested),
            Self::Requested {
                history,
                successor: _,
            } => {
                if history.pending(current)?.is_some() {
                    return Err(Denial::TransitionResumeRequired);
                }
                Ok(())
            }
        }
    }
    pub(crate) fn require_fresh_successor(
        &self,
        current: &ApplicationHomeBinding,
        proposed: &ApplicationHomeBinding,
    ) -> Result<(), Denial> {
        match self {
            Self::Current { history: _ } => Err(Denial::TransitionNotRequested),
            Self::Requested { history, successor } => {
                if successor != proposed {
                    return Err(Denial::TransitionPending);
                }
                if history.pending(current)?.is_some() {
                    return Err(Denial::TransitionResumeRequired);
                }
                Ok(())
            }
        }
    }
}
