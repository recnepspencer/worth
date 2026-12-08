use super::super::RuntimeWorldOwnerRoot;
use crate::branch::{
    ProductBranchObservation, ProductBranchRetirementReport, RuntimeWorldBranchRetirementDenial,
};

impl<D, I, E, Ctx, T> RuntimeWorldOwnerRoot<D, I, E, Ctx, T>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    /// Retirement releases the product reference this world owns and reports
    /// the component branches it created but must not delete itself.
    pub(super) fn retire_observed_branch(
        &self,
        observed: &ProductBranchObservation,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<ProductBranchRetirementReport, RuntimeWorldBranchRetirementDenial> {
        if let Err(cause) = self
            .owner_identity()
            .admit_incarnation(observed.owner_identity())
        {
            return Err(match cause {
                worth_proof::HomeIncarnationDenial::ForeignHome => {
                    RuntimeWorldBranchRetirementDenial::OwnerUnavailable
                }
                worth_proof::HomeIncarnationDenial::StaleIncarnation => {
                    RuntimeWorldBranchRetirementDenial::StaleIncarnation
                }
            });
        }
        let branch = observed.branch_identity();
        if observed.owner_identity() != self.owner_identity() {
            return Err(RuntimeWorldBranchRetirementDenial::OwnerUnavailable);
        }
        if !self.branch_service_is_available() {
            return Err(RuntimeWorldBranchRetirementDenial::OwnerUnavailable);
        }
        let _operation = self
            .reserve_creation_operation()
            .map_err(|()| RuntimeWorldBranchRetirementDenial::OwnerUnavailable)?;
        let _root_movement = self
            .state
            .branches
            .root_movement
            .try_lock()
            .map_err(|_| RuntimeWorldBranchRetirementDenial::OwnerUnavailable)?;
        if self
            .state
            .branches
            .is_adopted_root(observed.lifecycle_incarnation())
        {
            return Err(RuntimeWorldBranchRetirementDenial::OwnerUnavailable);
        }
        execution
            .consult()
            .map_err(RuntimeWorldBranchRetirementDenial::Request)?;
        let mut admitted = crate::head_move::admit_head_move(
            self.state.head_moves.get(),
            &crate::head_move::WorldHeadMove {
                branch: crate::head_move::relational_branch(observed.snapshot()),
                head: None,
                kind: crate::head_move::WorldHeadMoveKind::Retire,
                selected: None,
            },
        )
        .map_err(|_| RuntimeWorldBranchRetirementDenial::CrossBranchRefused)?;
        let released_product_reference = branch.clone();
        let mut owner_retirement_work = self
            .state
            .custody
            .reserve_retirement_work(branch, observed.lifecycle_incarnation())
            .map_err(|()| RuntimeWorldBranchRetirementDenial::CapacityExhausted)?;
        let (cell, incarnation, retirement, retirement_boundary) =
            if let Some(binding) = self.state.durable.as_ref() {
                self.retire_durable_observed_branch(binding, observed, execution, &mut admitted)?
            } else {
                self.state
                    .branches
                    .retire(observed, &admitted)
                    .map_err(map_retirement_denial)?
            };
        admitted.published();
        let (retired_head, released_product_head) = retirement.into_parts();
        // Drop the product-head and history custody after the registry lock
        // has been released. No component lifecycle/delete port is called.
        drop(cell);
        drop(released_product_head);
        // The component branches this exact occurrence asked its owners to
        // create become typed work for those owners. Runtime World releases the
        // custody charge by naming the work, never by deleting a component
        // reference itself.
        self.state.custody.drain_retirement_work_into(
            branch,
            incarnation,
            &mut owner_retirement_work,
        );
        Ok(ProductBranchRetirementReport::new(
            released_product_reference,
            retired_head,
            retirement_boundary,
            owner_retirement_work,
        ))
    }

    fn retire_durable_observed_branch(
        &self,
        binding: &std::sync::Arc<crate::durability::WorldDurableMediumBinding>,
        observed: &ProductBranchObservation,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        admitted: &mut crate::head_move::HeadMoveAdmission,
    ) -> Result<
        (
            crate::branch::ProductBranchReferenceCell,
            crate::identity::ProductBranchIncarnation,
            crate::branch::ProductBranchReferenceRetirement,
            Option<crate::identity::CompositeCommitIdentity>,
        ),
        RuntimeWorldBranchRetirementDenial,
    > {
        use crate::branch::ProductBranchReferenceCellDenial as CellDenial;
        use crate::durability::{
            WorldArtifactInput, WorldDurableArtifact, WorldDurablePublicationStop as Stop,
            WorldHeadInput,
        };
        let cell = self
            .state
            .branches
            .branch_cell_by_lifecycle(observed.lifecycle_incarnation())
            .ok_or(RuntimeWorldBranchRetirementDenial::AlreadyRetired)?;
        if let crate::branch::ProductBranchPurpose::WorkspaceGesture { parent_ordinal } =
            cell.purpose()
            && self
                .state
                .branches
                .branch_cell_by_lifecycle(crate::identity::ProductBranchIncarnation::issued(
                    self.owner_identity(),
                    parent_ordinal,
                ))
                .is_some_and(|parent| parent.has_pending_navigation())
        {
            return Err(RuntimeWorldBranchRetirementDenial::OwnerUnavailable);
        }
        let (permit, snapshot) = cell
            .begin_durable_retirement(observed.move_decision(), admitted)
            .map_err(|denial| match denial {
                CellDenial::Protection(denial) => {
                    RuntimeWorldBranchRetirementDenial::Protection(denial)
                }
                CellDenial::Retired => RuntimeWorldBranchRetirementDenial::AlreadyRetired,
                _ => RuntimeWorldBranchRetirementDenial::OwnerUnavailable,
            })?;
        if snapshot.branch() != observed.branch_identity()
            || snapshot.lifecycle() != observed.lifecycle_incarnation()
        {
            permit.proven_no_effect();
            return Err(RuntimeWorldBranchRetirementDenial::AlreadyRetired);
        }
        let head = match WorldHeadInput::from_snapshot(&snapshot) {
            Ok(head) => head,
            Err(_) => {
                permit.proven_no_effect();
                return Err(RuntimeWorldBranchRetirementDenial::OwnerUnavailable);
            }
        };
        let subject = match WorldDurableArtifact::from_input(
            WorldArtifactInput::BranchClosed {
                head,
                retiring_incarnation: binding.binding().incarnation(),
                closure: crate::durability::WorldBranchClosure::Retired,
                movement: super::reference_policy::recorded_decision(observed),
            },
            execution,
        ) {
            Ok(subject) => subject,
            Err(crate::durability::WorldDurableMediumDenial::Request(denial)) => {
                permit.proven_no_effect();
                return Err(RuntimeWorldBranchRetirementDenial::Request(denial));
            }
            Err(_) => {
                permit.proven_no_effect();
                return Err(RuntimeWorldBranchRetirementDenial::CapacityExhausted);
            }
        };
        use crate::durability::WorldDurableSettlementStop as Settlement;
        // The closure record carries the admitted plan in its member.
        let _offer = match admitted.offer_durable(
            binding,
            worth_foundational::facade::WorldDurableJournal::Branches,
        ) {
            Ok(offer) => offer,
            Err(_) => {
                permit.proven_no_effect();
                return Err(RuntimeWorldBranchRetirementDenial::OwnerUnavailable);
            }
        };
        match binding.publish_until_settled(&subject, execution, None) {
            Ok(_) => {}
            Err(Settlement::PendingRequest(denial)) => {
                // The branch must stay fenced until reopen settles this frame.
                return Err(RuntimeWorldBranchRetirementDenial::PendingRequest(denial));
            }
            Err(Settlement::Publication(Stop::Refused(refusal))) => {
                permit.proven_no_effect();
                return Err(match refusal.into_cause() {
                    crate::durability::WorldDurableMediumDenial::Request(denial) => {
                        RuntimeWorldBranchRetirementDenial::Request(denial)
                    }
                    _ => RuntimeWorldBranchRetirementDenial::OwnerUnavailable,
                });
            }
            Err(Settlement::Publication(Stop::Busy | Stop::BlockedByPriorBarrier { .. })) => {
                permit.proven_no_effect();
                return Err(RuntimeWorldBranchRetirementDenial::OwnerUnavailable);
            }
            Err(Settlement::Publication(_)) => {
                return Err(RuntimeWorldBranchRetirementDenial::OwnerUnavailable);
            }
        }
        self.state
            .branches
            .retire_permitted(observed, permit)
            .map_err(map_retirement_denial)
    }
}

fn map_retirement_denial(
    denial: crate::branch::registry::ProductBranchRegistryDenial,
) -> RuntimeWorldBranchRetirementDenial {
    use crate::branch::registry::ProductBranchRegistryDenial;

    match denial {
        ProductBranchRegistryDenial::AlreadyRetired => {
            RuntimeWorldBranchRetirementDenial::AlreadyRetired
        }
        ProductBranchRegistryDenial::CapacityExhausted => {
            RuntimeWorldBranchRetirementDenial::CapacityExhausted
        }
        ProductBranchRegistryDenial::Protection(denial) => {
            RuntimeWorldBranchRetirementDenial::Protection(denial)
        }
        ProductBranchRegistryDenial::ForeignOwner
        | ProductBranchRegistryDenial::AlreadyInstalled
        | ProductBranchRegistryDenial::ReservationMissing
        | ProductBranchRegistryDenial::IdentityMismatch
        | ProductBranchRegistryDenial::NameAlreadyReserved
        | ProductBranchRegistryDenial::NameAlreadyInstalled
        | ProductBranchRegistryDenial::BranchAlreadyInstalled
        | ProductBranchRegistryDenial::LifecycleAlreadyInstalled => {
            RuntimeWorldBranchRetirementDenial::OwnerUnavailable
        }
    }
}
