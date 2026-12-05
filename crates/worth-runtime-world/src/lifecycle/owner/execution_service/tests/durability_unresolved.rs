//! A Relational publication whose durable fate is unknown may already be
//! durable, so World retains it as an owner effect instead of reporting
//! no-effect, and offers only release, inspection and owner closure.
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use worth_relational::facade::durability::{
    DurablePublicationFate, RelationalBranchTransitionArtifact, RelationalCanonicalCommitArtifact,
    RelationalDurableMedium, RelationalDurableMediumFailure, RelationalDurableMediumStop,
};
use worth_relational::facade::runtime::RelationalRuntimeApi;

use super::*;

#[path = "durability_unresolved/history_fixture.rs"]
pub(super) mod history_fixture;
#[path = "durability_unresolved/journal.rs"]
mod journal;

use self::history_fixture::{scripted_history_binding, setup_history_chain};
use self::journal::JournalContents;

/// A durable medium that commits until it is told, through the switch the
/// test keeps, to leave the next publication's fate unknown, as a crash after
/// the medium's effect would. Branch transitions are answered the same way.
#[derive(Debug, Default)]
struct UnresolvingMedium {
    unresolve_next: Arc<AtomicBool>,
    journal: Arc<JournalContents>,
}

impl UnresolvingMedium {
    fn answer(&self) -> DurablePublicationFate<RelationalDurableMediumFailure> {
        if self.unresolve_next.swap(false, Ordering::AcqRel) {
            return DurablePublicationFate::Indeterminate {
                detail: RelationalDurableMediumStop::Storage.into(),
            };
        }
        DurablePublicationFate::Committed
    }
}

impl RelationalDurableMedium for UnresolvingMedium {
    fn cold_source(
        &self,
    ) -> Arc<dyn worth_relational::facade::durability::RelationalDurableColdSource> {
        self.journal.clone()
    }
    fn read_transition(
        &self,
        sequence: worth_relational::facade::branch::RelationalBranchTransitionSequence,
    ) -> Result<
        RelationalBranchTransitionArtifact,
        worth_relational::facade::durability::RelationalDurableTransitionReadFailure,
    > {
        self.journal.transitions.lock().unwrap().iter()
            .find(|artifact| artifact.sequence() == sequence).cloned()
            .ok_or(worth_relational::facade::durability::RelationalDurableTransitionReadFailure::Missing(sequence))
    }

    fn publish(
        &self,
        artifact: &RelationalCanonicalCommitArtifact,
    ) -> DurablePublicationFate<RelationalDurableMediumFailure> {
        self.journal.commits.lock().unwrap().push(artifact.clone());
        self.answer()
    }

    fn publish_transition(
        &self,
        artifact: &RelationalBranchTransitionArtifact,
        _request: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> DurablePublicationFate<RelationalDurableMediumFailure> {
        self.journal
            .transitions
            .lock()
            .unwrap()
            .push(artifact.clone());
        self.answer()
    }
}

#[test]
fn unresolved_relational_durability_retains_a_possible_effect() {
    let medium = UnresolvingMedium::default();
    let unresolve_next = Arc::clone(&medium.unresolve_next);
    let relational = RelationalRuntimeApi::builder()
        .build_durable(Box::new(medium))
        .expect("valid native runtime configuration");
    let mut fixture =
        reference_test_fixture::real_fixture_with_relational_runtime(relational, 12, 12);
    let owner = Arc::new(
        TestOwner::new(fixture.owner_inputs(
            budgets(4),
            RuntimeWorldClock::new(std::sync::Arc::new(
                worth_execution::time::TimeSampler::new(std::sync::Arc::new(
                    worth_execution::time::ControlledTime::at_unix_secs(0),
                )),
            )),
        ))
        .expect("managed owner construction"),
    );
    let expected = match owner.bootstrap_root(fixture.bootstrap_intent()) {
        RuntimeWorldBootstrapOutcome::Performed(performed) => performed.product_branch().clone(),
        RuntimeWorldBootstrapOutcome::NoEffect(no_effect) => {
            panic!("bootstrap unexpectedly denied: {:?}", no_effect.cause())
        }
    };
    let serial_request = worth_execution::SerialRequest::from_memory(
        worth_execution::SerialMemoryBudget::from_policy(&owner.state.execution.request_policy()),
        worth_execution::CancellationToken::new(),
        None,
    );
    let execution = worth_execution::ExecutionRequest::serial(&serial_request);
    let prepared = prepare_relational(&execution, &fixture, &owner, &expected, "unresolved");
    unresolve_next.store(true, Ordering::Release);

    let retained = match execute_without_signal(execution, &owner, prepared) {
        OwnerExecutionOutcome::ProductUnpublished(retained) => retained,
        other => panic!("an unresolved durable fate is never no-effect: {other:?}"),
    };

    assert_eq!(
        retained.cause(),
        ProductUnpublishedCause::RelationalDurabilityUnresolved
    );
    assert_eq!(retained.owner_effect_count(), 1);
    assert_eq!(
        retained.progress().relational_posture(),
        RelationalAttemptProgressPosture::DurabilityUnresolved
    );
    assert_eq!(
        retained.progress().signal_posture(),
        SignalAttemptProgressPosture::Untouched
    );
    assert!(!retained.progress().relational_requires_settlement());
    assert_eq!(
        retained.next_actions(),
        [
            ProductUnpublishedNextAction::ReleaseObligations,
            ProductUnpublishedNextAction::Inspect,
            ProductUnpublishedNextAction::CloseOwner,
        ],
        "nothing is settled or settleable here; reopening the owner resolves the fate"
    );
    assert_eq!(
        RuntimeWorldObservationService::observe_product_branch(
            owner.as_ref(),
            &expected.branch_identity().clone(),
        )
        .expect("the product branch stays observable")
        .snapshot(),
        expected.snapshot(),
        "the product head does not move for an unresolved owner effect"
    );
}

#[derive(Debug, Clone, Copy)]
pub(super) enum ScriptedHistoryAnswer {
    Commit,
    Busy,
    Unresolved,
}

#[derive(Debug)]
pub(super) struct ScriptedHistoryMedium {
    binding: crate::durability::WorldDurableHomeBinding,
    pub(super) answers: Mutex<std::collections::VecDeque<ScriptedHistoryAnswer>>,
    next_position: Mutex<u64>,
}

impl ScriptedHistoryMedium {
    pub(super) fn new(answers: Vec<ScriptedHistoryAnswer>) -> Arc<Self> {
        Arc::new(Self {
            binding: scripted_history_binding(),
            answers: Mutex::new(answers.into()),
            next_position: Mutex::new(1),
        })
    }
}

impl crate::durability::RuntimeWorldDurableMedium for ScriptedHistoryMedium {
    fn binding(&self) -> &crate::durability::WorldDurableHomeBinding {
        &self.binding
    }
    fn publication_task_posture(&self) -> crate::durability::WorldPublicationTaskPosture {
        crate::durability::WorldPublicationTaskPosture::Terminal
    }
    fn retire_for_home(
        &self,
        _: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<(), crate::durability::WorldDurableMediumDenial> {
        Ok(())
    }
    fn capture_checkpoint_source(
        &self,
        _: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<
        Box<dyn crate::durability::WorldCheckpointReadSource>,
        crate::durability::WorldDurableMediumDenial,
    > {
        Err(crate::durability::WorldDurableMediumDenial::Unavailable)
    }
    fn advance_publication(
        &self,
        subject: &crate::durability::WorldDurableArtifact,
        _: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> crate::durability::WorldPublicationObservation {
        use crate::durability::{
            WorldDurableMediumDenial as Denial, WorldPublicationCompletion as Completion,
            WorldPublicationObservation as Obs,
        };
        use worth_foundational::Sha256Digest;
        match self
            .answers
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(ScriptedHistoryAnswer::Commit)
        {
            ScriptedHistoryAnswer::Commit => {
                let mut pos = self.next_position.lock().unwrap();
                let current = std::num::NonZeroU64::new(*pos).unwrap();
                *pos += 1;
                let digest = worth_foundational_identities::facade::CanonicalDigestId::new({
                    let mut digest = Sha256Digest::default();
                    digest.update(subject.as_bytes());
                    digest.finish()
                });
                Obs::Finished(Completion::committed(
                    worth_foundational::facade::WorldDurableJournal::Custody,
                    current,
                    digest,
                ))
            }
            ScriptedHistoryAnswer::Busy => {
                Obs::Finished(Completion::proven_no_effect(Denial::PublicationBusy))
            }
            ScriptedHistoryAnswer::Unresolved => {
                Obs::Finished(Completion::indeterminate(Denial::PublicationUnresolved))
            }
        }
    }
}

#[test]
fn second_frame_busy_and_indeterminate_history_retirement_account_prefix_and_fences() {
    use crate::durability::WorldDurableMediumBinding;
    use crate::history::{CompositeHistoryCatalogDenial, HistoryReclamationDenial};
    // Case 1: 4 interior commits (2 chunks of 2); frame 1 commits, frame 2 returns Busy.
    let (_fx1, owner, chain, _rg1, _tg1) = setup_history_chain(5);
    let policy = owner.state.execution.request_policy();
    let serial = worth_execution::SerialRequest::from_policy(
        &policy,
        worth_execution::CancellationSource::new().token(),
        None,
    );
    let exec = worth_execution::ExecutionRequest::serial(&serial);
    let medium = ScriptedHistoryMedium::new(vec![
        ScriptedHistoryAnswer::Commit,
        ScriptedHistoryAnswer::Busy,
    ]);
    let binding = Arc::new(WorldDurableMediumBinding::new(medium.clone(), &exec).unwrap());
    let pending = owner
        .state
        .history
        .begin_durable_retire_unprotected_history(chain.last().unwrap().identity())
        .unwrap();
    let err = owner
        .drive_durable_history_retirement_with_chunk_size(&binding, pending, 2, &exec)
        .unwrap_err();
    assert!(matches!(
        err,
        HistoryReclamationDenial::PartialPublication { ref reclaimed, resume_from: None, indeterminate: false, request_stop: None }
            if reclaimed == &[chain[1].identity().clone(), chain[2].identity().clone()]
    ));
    assert!(
        owner.state.history.lookup(chain[1].identity()).is_none()
            && owner.state.history.lookup(chain[2].identity()).is_none()
    );
    drop(
        owner
            .state
            .history
            .protect_explicit_commit(chain[3].as_ref())
            .expect("suffix unfenced"),
    );
    medium
        .answers
        .lock()
        .unwrap()
        .push_back(ScriptedHistoryAnswer::Commit);
    let retry = owner
        .state
        .history
        .begin_durable_retire_unprotected_history(chain.last().unwrap().identity())
        .unwrap();
    let (reclaimed, held) = owner
        .drive_durable_history_retirement_with_chunk_size(&binding, retry, 2, &exec)
        .unwrap();
    assert!(held.is_none());
    assert_eq!(
        reclaimed,
        vec![chain[3].identity().clone(), chain[4].identity().clone()]
    );

    // Case 2: 6 interior commits (3 chunks of 2); frame 1 commits, frame 2 is Unresolved.
    let (_fx2, owner2, chain2, _rg2, _tg2) = setup_history_chain(7);
    let medium2 = ScriptedHistoryMedium::new(vec![
        ScriptedHistoryAnswer::Commit,
        ScriptedHistoryAnswer::Unresolved,
    ]);
    let binding2 = Arc::new(WorldDurableMediumBinding::new(medium2, &exec).unwrap());
    let pending2 = owner2
        .state
        .history
        .begin_durable_retire_unprotected_history(chain2.last().unwrap().identity())
        .unwrap();
    let err2 = owner2
        .drive_durable_history_retirement_with_chunk_size(&binding2, pending2, 2, &exec)
        .unwrap_err();
    assert!(matches!(
        err2,
        HistoryReclamationDenial::PartialPublication { ref reclaimed, resume_from: None, indeterminate: true, request_stop: None }
            if reclaimed == &[chain2[1].identity().clone(), chain2[2].identity().clone()]
    ));
    assert!(owner2.state.history.lookup(chain2[1].identity()).is_none());
    assert!(matches!(
        owner2
            .state
            .history
            .protect_explicit_commit(chain2[3].as_ref()),
        Err(CompositeHistoryCatalogDenial::UnknownProtectionTarget(_))
    ));
    // Retrying on the SAME already-blocked binding must NOT fence the never-submitted suffix [5, 6].
    let same_binding_retry = owner2
        .state
        .history
        .begin_durable_retire_unprotected_history(chain2.last().unwrap().identity())
        .unwrap();
    assert_eq!(
        same_binding_retry.remaining(),
        &[chain2[5].identity().clone(), chain2[6].identity().clone()]
    );
    assert!(matches!(
        owner2.drive_durable_history_retirement_with_chunk_size(
            &binding2,
            same_binding_retry,
            2,
            &exec
        ),
        Err(HistoryReclamationDenial::OwnerUnavailable(_))
    ));
    drop(
        owner2
            .state
            .history
            .protect_explicit_commit(chain2[5].as_ref())
            .expect("same-binding retry left frame 3 unfenced"),
    );
    drop(
        owner2
            .state
            .history
            .protect_explicit_commit(chain2[6].as_ref())
            .expect("same-binding retry left frame 3 tail unfenced"),
    );
    let retry2 = owner2
        .state
        .history
        .begin_durable_retire_unprotected_history(chain2.last().unwrap().identity())
        .unwrap();
    assert_eq!(
        retry2.remaining(),
        &[chain2[5].identity().clone(), chain2[6].identity().clone()]
    );
    let fresh = Arc::new(
        WorldDurableMediumBinding::new(
            ScriptedHistoryMedium::new(vec![ScriptedHistoryAnswer::Commit]),
            &exec,
        )
        .unwrap(),
    );
    let (reclaimed2, _) = owner2
        .drive_durable_history_retirement_with_chunk_size(&fresh, retry2, 2, &exec)
        .unwrap();
    assert_eq!(
        reclaimed2,
        vec![chain2[5].identity().clone(), chain2[6].identity().clone()]
    );
    assert!(matches!(
        owner2
            .state
            .history
            .protect_explicit_commit(chain2[3].as_ref()),
        Err(CompositeHistoryCatalogDenial::UnknownProtectionTarget(_))
    ));
}
