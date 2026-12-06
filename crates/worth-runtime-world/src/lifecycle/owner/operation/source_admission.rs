//! Publication rejects stale Home authority before reservation or lowering.
use super::*;
use crate::branch::{ProductBranchReferenceCell, ProductBranchReferenceCellDenial};
use crate::durability::WorldDurableMediumDenial;
use crate::publication::WorldOpenAttemptRefusal;

impl<D, I, E, Ctx, T> RuntimeWorldOwnerRoot<D, I, E, Ctx, T>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    pub(super) fn admit_publication_source(
        &self,
        expected: &ProductBranchObservation,
    ) -> Result<crate::branch::ProductBranchReferenceSnapshot, NoEffectCompositePublication> {
        let cell = self.publication_source_cell(expected)?;
        // A move the rules forbid now is refused before any owner acts. The
        // movement is judged again when it happens.
        cell.would_admit(expected.publication_kind(), expected.move_decision())
            .map_err(|denial| {
                NoEffectCompositePublication::new(
                    NoEffectCause::BranchProtection(denial),
                    Some(expected.clone()),
                )
            })?;
        Ok(cell.atomic_snapshot())
    }

    pub(super) fn admit_durable_publication_source(
        &self,
        expected: &ProductBranchObservation,
    ) -> Result<crate::branch::ProductBranchReferenceSnapshot, WorldOpenAttemptRefusal> {
        use ProductBranchReferenceCellDenial as Cell;
        use WorldOpenAttemptRefusal as Refusal;

        let cell = self
            .publication_source_cell(expected)
            .map_err(Refusal::Reservation)?;
        cell.preflight_durable_movement(expected).map_err(|loss| {
            let cause = match loss.cell_denial() {
                Cell::MovementInFlight => {
                    return Refusal::Durable(WorldDurableMediumDenial::PublicationBusy)
                }
                Cell::RecoveryRequired => {
                    return Refusal::Durable(WorldDurableMediumDenial::PublicationUnresolved)
                }
                Cell::Retired | Cell::ExpectedHeadMismatch(_) => {
                    NoEffectCause::StaleExpectedProductHead
                }
                Cell::Protection(denial) => NoEffectCause::BranchProtection(*denial),
                _ => NoEffectCause::OwnerDeniedBeforeEffect,
            };
            Refusal::Reservation(
                NoEffectCompositePublication::new(cause, Some(expected.clone()))
                    .with_observed_head(Some(loss.observed_head().clone())),
            )
        })
    }

    fn publication_source_cell(
        &self,
        expected: &ProductBranchObservation,
    ) -> Result<ProductBranchReferenceCell, NoEffectCompositePublication> {
        if let Err(cause) = self
            .owner_identity()
            .admit_incarnation(expected.owner_identity())
        {
            let cause = match cause {
                worth_proof::HomeIncarnationDenial::StaleIncarnation => {
                    NoEffectCause::StaleIncarnation
                }
                worth_proof::HomeIncarnationDenial::ForeignHome => {
                    NoEffectCause::OwnerDeniedBeforeEffect
                }
            };
            return Err(NoEffectCompositePublication::new(
                cause,
                Some(expected.clone()),
            ));
        }
        if self.owner_identity() != expected.owner_identity() {
            return Err(NoEffectCompositePublication::new(
                NoEffectCause::OwnerDeniedBeforeEffect,
                Some(expected.clone()),
            ));
        }
        if !self.is_open_and_bootstrapped() {
            return Err(NoEffectCompositePublication::new(
                NoEffectCause::OwnerUnavailable,
                Some(expected.clone()),
            ));
        }
        self.state
            .branches
            .branch_cell(expected.branch_identity())
            .ok_or_else(|| {
                NoEffectCompositePublication::new(
                    NoEffectCause::OwnerUnavailable,
                    Some(expected.clone()),
                )
            })
    }
}
