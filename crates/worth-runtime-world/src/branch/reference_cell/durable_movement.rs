//! The authoritative reference cell owns an accepted durable movement through
//! Store I/O. No reference lock crosses that I/O or a custody destructor.
use super::*;
use crate::durability::{ActualWorldPublication, WorldDurableArtifact};
use worth_proof::DurablyCommitted;

#[derive(Debug, Default)]
pub(super) enum ProductMovementPhase {
    #[default]
    Idle,
    MovementInFlight {
        subject: WorldDurableArtifact,
        committed: Option<DurablyCommitted<ActualWorldPublication>>,
    },
    CreationInFlight(Box<super::durable_creation::WorldCreationCellCustody>),
    CreationRecoveryRequired(Box<super::durable_creation::WorldCreationCellCustody>),
    RetirementInFlight,
    RetirementRecoveryRequired,
    ProtectionInFlight,
    ProtectionRecoveryRequired,
    /// A workspace step is journaled and its components are moving.
    NavigationInFlight,
    /// A step's journal record or a moved component may disagree with the
    /// reference; reopen reconciles them.
    NavigationRecoveryRequired,
    Archived,
    RecoveryRequired {
        _subject: WorldDurableArtifact,
        _committed: Option<DurablyCommitted<ActualWorldPublication>>,
    },
}
impl ProductMovementPhase {
    pub(super) fn denial(&self) -> Option<ProductBranchReferenceCellDenial> {
        match self {
            Self::Idle => None,
            Self::Archived => Some(ProductBranchReferenceCellDenial::Retired),
            Self::MovementInFlight { .. }
            | Self::CreationInFlight(_)
            | Self::ProtectionInFlight
            | Self::NavigationInFlight
            | Self::RetirementInFlight => Some(ProductBranchReferenceCellDenial::MovementInFlight),
            Self::RecoveryRequired { .. }
            | Self::CreationRecoveryRequired(_)
            | Self::ProtectionRecoveryRequired
            | Self::NavigationRecoveryRequired
            | Self::RetirementRecoveryRequired => {
                Some(ProductBranchReferenceCellDenial::RecoveryRequired)
            }
        }
    }

    pub(super) fn blocks_live_observation(&self) -> bool {
        self.is_archived()
            || matches!(
                self,
                Self::RetirementInFlight | Self::RetirementRecoveryRequired
            )
    }

    pub(super) fn is_archived(&self) -> bool {
        match self {
            Self::Archived => true,
            Self::CreationInFlight(original) | Self::CreationRecoveryRequired(original) => {
                original.from_archive
            }
            _ => false,
        }
    }
}

/// Only the exact current cell can issue this operation. Losing it keeps the
/// same subject and actual acknowledgement in that cell until fresh recovery.
#[derive(Debug)]
pub(crate) struct WorldProductMovementPermit {
    cell: ProductBranchReferenceCell,
    subject: WorldDurableArtifact,
    armed: bool,
    control: Option<Arc<crate::publication::HomeTransitionEffectControlState>>,
}
impl ProductBranchReferenceCell {
    /// Refuse before staging an open when an existing movement owns the source.
    /// The durable compare still acquires the actual permit at publication.
    pub(crate) fn preflight_durable_movement(
        &self,
        expected: &ProductBranchObservation,
    ) -> Result<ProductBranchReferenceSnapshot, ProductBranchReferenceLoss> {
        let current = self.state.read();
        let denial = current.durable_movement_denial(expected).or_else(|| {
            self.policy
                .admit(
                    &current,
                    expected.publication_kind(),
                    expected.move_decision(),
                )
                .err()
        });
        match denial {
            Some(denial) => Err(ProductBranchReferenceLoss {
                denial,
                observed_head: current.snapshot.clone(),
            }),
            None => Ok(current.snapshot.clone()),
        }
    }

    pub(crate) fn begin_durable_movement(
        &self,
        expected: &ProductBranchObservation,
        subject: WorldDurableArtifact,
    ) -> Result<WorldProductMovementPermit, ProductBranchReferenceLoss> {
        let mut current = self.state.write();
        let denial = (!is_original_occurrence(&subject, expected))
            .then_some(ProductBranchReferenceCellDenial::DurableSubjectMismatch)
            .or_else(|| current.durable_movement_denial(expected));
        // The rules are judged here, where the head can no longer move before
        // the occurrence that carries the decision is durable.
        let denial = denial.or_else(|| {
            let crate::durability::WorldRecord::Occurrence { open, .. } = subject.record() else {
                unreachable!("the subject was matched to its occurrence")
            };
            self.policy
                .admit(&current, open.move_kind(), open.movement.as_ref())
                .err()
        });
        if let Some(denial) = denial {
            return Err(ProductBranchReferenceLoss {
                denial,
                observed_head: current.snapshot.clone(),
            });
        }
        current.movement = ProductMovementPhase::MovementInFlight {
            subject: subject.clone(),
            committed: None,
        };
        Ok(WorldProductMovementPermit {
            cell: self.clone(),
            subject,
            armed: true,
            control: None,
        })
    }
}

impl ProductBranchReferenceImage {
    fn durable_movement_denial(
        &self,
        expected: &ProductBranchObservation,
    ) -> Option<ProductBranchReferenceCellDenial> {
        if self.protection.is_none() {
            return Some(ProductBranchReferenceCellDenial::Retired);
        }
        expected
            .mismatch_against_snapshot(&self.snapshot)
            .map(ProductBranchReferenceCellDenial::ExpectedHeadMismatch)
            .or_else(|| self.movement.denial())
    }
}

impl WorldProductMovementPermit {
    pub(crate) fn bind_home_transition_control(
        &mut self,
        control: Option<Arc<crate::publication::HomeTransitionEffectControlState>>,
    ) {
        self.control = control;
    }

    pub(super) fn refuse_head_movement(&self) -> bool {
        self.control.as_ref().is_some_and(|control| {
            control
                .fire(crate::publication::WorldHomeTransitionEffectInterruption::RefuseHeadMovement)
        })
    }

    pub(super) fn after_committed(&self) {
        if self.control.as_ref().is_some_and(|control| {
            control.fire(
                crate::publication::WorldHomeTransitionEffectInterruption::UnwindAfterHeadMovement,
            )
        }) {
            panic!("receiver interrupted the original continuation after its committed head swap");
        }
    }
    /// Retain the actual witness before materialization or any other work that
    /// could unwind. No caller-provided fate is accepted here.
    pub(crate) fn acknowledge(&mut self, witness: DurablyCommitted<ActualWorldPublication>) {
        let mut current = self.cell.state.write();
        let ProductMovementPhase::MovementInFlight { subject, committed } = &mut current.movement
        else {
            panic!("the owned movement remains installed");
        };
        assert!(subject.same_subject(&self.subject));
        assert!(
            committed.is_none(),
            "one actual acknowledgement per movement"
        );
        *committed = Some(witness);
    }

    pub(crate) fn admit_candidate(
        &self,
        candidate: &ProductBranchReferenceSnapshot,
    ) -> Result<(), ProductBranchReferenceLoss> {
        let current = self.cell.state.read();
        super::successor_validation::validate_successor_snapshot(&current.snapshot, candidate)
            .and_then(|()| self.validate_occurrence_commit(candidate.selected_commit()))
            .map_err(|denial| ProductBranchReferenceLoss {
                denial,
                observed_head: current.snapshot.clone(),
            })
    }

    pub(super) fn validate_occurrence_successor(
        &self,
        current: &ProductBranchReferenceSnapshot,
        successor: &ProductBranchHeadProtection,
    ) -> Result<(), ProductBranchReferenceCellDenial> {
        validate_successor(current, successor)?;
        self.validate_occurrence_commit(successor.snapshot().selected_commit())
    }

    fn validate_occurrence_commit(
        &self,
        commit: &crate::identity::CompositeCommitIdentity,
    ) -> Result<(), ProductBranchReferenceCellDenial> {
        let crate::durability::WorldRecord::Occurrence { open, .. } = self.subject.record() else {
            return Err(ProductBranchReferenceCellDenial::DurableSubjectMismatch);
        };
        if commit.owner_identity().durable() != Some(open.commit.owner())
            || commit.ordinal() != open.commit.ordinal()
        {
            return Err(ProductBranchReferenceCellDenial::DurableSubjectMismatch);
        }
        Ok(())
    }

    /// Proven no effect is the sole explicit cancellation of this cell phase.
    /// An unresolved operation and ordinary Drop cannot clear its barrier.
    pub(crate) fn proven_no_effect(mut self) {
        let previous = {
            let mut current = self.cell.state.write();
            let ProductMovementPhase::MovementInFlight {
                subject,
                committed: None,
            } = &current.movement
            else {
                panic!("only a movement without an acknowledgement can prove no effect");
            };
            assert!(subject.same_subject(&self.subject));
            std::mem::take(&mut current.movement)
        };
        self.armed = false;
        drop(previous);
    }

    pub(crate) fn publish_recorded(
        mut self,
        expected: &ProductBranchObservation,
        candidate: &ProductBranchReferenceSnapshot,
        successor: &mut Option<ProductBranchHeadProtection>,
        publication: crate::history::PreparedPublicationRecord,
        admitted: &crate::head_move::HeadMoveAdmission,
    ) -> Result<ProductBranchReferenceMovement, ProductBranchReferenceLoss> {
        let result = self.cell.replace_expected_permitted(
            expected,
            candidate,
            successor,
            |successor| successor,
            Some(publication),
            Some(&self),
            admitted,
        );
        if result.is_ok() {
            self.armed = false;
        }
        result
    }

    /// The caller prearms its retained reopen-required phase before consuming
    /// this permit. A loss or post-swap unwind cannot restore a spent phase.
    pub(crate) fn publish_readmitted(
        mut self,
        expected: &ProductBranchObservation,
        successor: &mut Option<ProductBranchHeadProtection>,
        record: &crate::history::ReadmittedPublicationRecord,
    ) -> Result<ProductBranchReferenceMovement, ProductBranchReferenceLoss> {
        assert_eq!(&record.before, expected.snapshot());
        assert_eq!(
            successor.as_ref().expect("retained successor").snapshot(),
            &record.after
        );
        let _actual_location = record.location();
        // The occurrence is durable truth recovered at readmission; the
        // provider is rebuilt from the readmitted heads.
        let admitted = crate::head_move::readmitted_head();
        let result = self.cell.replace_expected_permitted(
            expected,
            &record.after,
            successor,
            |slot| slot,
            None,
            Some(&self),
            &admitted,
        );
        if result.is_ok() {
            self.armed = false;
        }
        result
    }

    pub(super) fn admits(&self, phase: &ProductMovementPhase) -> bool {
        matches!(phase, ProductMovementPhase::MovementInFlight { subject, committed: Some(_) }
            if subject.same_subject(&self.subject))
    }
}

fn is_original_occurrence(
    subject: &WorldDurableArtifact,
    expected: &ProductBranchObservation,
) -> bool {
    let crate::durability::WorldRecord::Occurrence { open, .. } = subject.record() else {
        return false;
    };
    expected.owner_identity().durable() == Some(open.expected.branch.owner())
        && expected.branch_identity().name().as_str() == open.expected.branch.name()
        && expected.lifecycle_incarnation().ordinal() == open.expected.incarnation.ordinal()
        && expected.reference_generation().get() == open.expected.generation.get()
        && expected.selected_commit().ordinal() == open.expected.commit.ordinal()
}
impl Drop for WorldProductMovementPermit {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let mut current = self.cell.state.write();
        let previous = std::mem::take(&mut current.movement);
        current.movement = match previous {
            ProductMovementPhase::MovementInFlight { subject, committed }
                if subject.same_subject(&self.subject) =>
            {
                ProductMovementPhase::RecoveryRequired {
                    _subject: subject,
                    _committed: committed,
                }
            }
            phase @ (ProductMovementPhase::Idle
            | ProductMovementPhase::Archived
            | ProductMovementPhase::MovementInFlight { .. }
            | ProductMovementPhase::RecoveryRequired { .. }
            | ProductMovementPhase::CreationInFlight(_)
            | ProductMovementPhase::CreationRecoveryRequired(_)
            | ProductMovementPhase::RetirementInFlight
            | ProductMovementPhase::RetirementRecoveryRequired
            | ProductMovementPhase::ProtectionInFlight
            | ProductMovementPhase::ProtectionRecoveryRequired
            | ProductMovementPhase::NavigationInFlight
            | ProductMovementPhase::NavigationRecoveryRequired) => phase,
        };
    }
}

impl ProductMovementPhase {
    pub(super) fn consume_committed(&mut self) -> WorldDurableArtifact {
        let Self::MovementInFlight { subject, committed } = self else {
            panic!("durable movement is installed");
        };
        committed
            .take()
            .expect("live CAS requires the actual committed witness")
            .consume(|actual| {
                let actual = actual.into_subject();
                assert!(
                    actual.same_subject(subject),
                    "the actual original subject authorizes this CAS"
                );
                actual
            })
    }
}
