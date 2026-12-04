use super::super::WorthQueryProductSharedRoot;

impl WorthQueryProductSharedRoot {
    /// Delivers a performed change only inside this root's installed advancement.
    #[doc(hidden)]
    pub fn deliver_performed_relational_change(
        &self,
        phase: &crate::domain_computation::primary_graph::application_contribution::request_execution::advancement::phase_custody::WorthQueryAdvancementPhase<'_>,

        lowering: &worth_runtime_bridge::facade::BridgeConditionalSignalBasisBinding,
        dependency_ordinal: usize,
        change: super::WorthQueryPerformedRelationalProductChange,
    ) -> Result<
        super::WorthQueryPerformedRelationalProductChangeDeliveryOutcome,
        super::WorthQueryPerformedRelationalProductChangeDeliveryDenial,
    > {
        use super::{
            WorthQueryPerformedRelationalProductChangeDeliveryDenial as Denial,
            WorthQueryPerformedRelationalProductChangeDeliveryDenialKind as Kind,
        };
        if let Err(cause) = phase.request_for_owner(self.owner_identity) {
            return Err(Denial::new(
                Kind::ExecutionRequest(cause.into()),
                "delivery phase belongs to another installed runtime",
                change,
            ));
        }
        if !self.accepts_performed_change(&change) {
            return Err(Denial::new(
                Kind::ForeignProductRoot,
                "performed product change belongs to another application root",
                change,
            ));
        }
        let bridge = match self.bridge.upgrade() {
            Some(bridge) => bridge,
            None => {
                return Err(Denial::new(
                    Kind::BridgeRuntimeClosed,
                    "the sealed Bridge runtime is no longer live",
                    change,
                ));
            }
        };
        let bridge = bridge
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.deliver_performed_relational_change_with_bridge(
            phase,
            &bridge,
            lowering,
            dependency_ordinal,
            change,
        )
    }

    /// Delivers a performed change using the caller's already-held Bridge read
    /// guard, preserving the strict `bridge -> operation` lock order without
    /// dropping and reacquiring the Bridge `RwLock`.
    #[doc(hidden)]
    pub fn deliver_performed_relational_change_with_bridge(
        &self,
        phase: &crate::domain_computation::primary_graph::application_contribution::request_execution::advancement::phase_custody::WorthQueryAdvancementPhase<'_>,
        bridge: &worth_query_execution_contracts::facade::ConditionalExecutionOwner<'_>,
        lowering: &worth_runtime_bridge::facade::BridgeConditionalSignalBasisBinding,
        dependency_ordinal: usize,
        change: super::WorthQueryPerformedRelationalProductChange,
    ) -> Result<
        super::WorthQueryPerformedRelationalProductChangeDeliveryOutcome,
        super::WorthQueryPerformedRelationalProductChangeDeliveryDenial,
    > {
        use super::{
            WorthQueryPerformedRelationalProductChangeDeliveryDenial as Denial,
            WorthQueryPerformedRelationalProductChangeDeliveryDenialKind as Kind,
        };
        let execution = match phase.request_for_owner(self.owner_identity) {
            Ok(execution) => execution,
            Err(cause) => {
                return Err(Denial::new(
                    Kind::ExecutionRequest(cause.into()),
                    "delivery phase belongs to another installed runtime",
                    change,
                ));
            }
        };
        if !self.accepts_performed_change(&change) {
            return Err(Denial::new(
                Kind::ForeignProductRoot,
                "performed product change belongs to another application root",
                change,
            ));
        }
        if self.bridge.upgrade().is_none() {
            return Err(Denial::new(
                Kind::BridgeRuntimeClosed,
                "the sealed Bridge runtime is no longer live",
                change,
            ));
        }
        if self
            .product_identity
            .environments
            .get()
            .and_then(|governance| {
                governance.environment(change.product_branch_identity().name().as_str())
            })
            .is_some()
        {
            return Err(Denial::new(
                Kind::ConditionalProductAdmission,
                "forks share their Home's Signal basis",
                change,
            ));
        }
        let signal_basis = lowering;
        if signal_basis.signal_basis().admission_identity()
            != change.signal_basis().admission_identity()
        {
            return Err(Denial::new(
                Kind::ForeignProductOccurrence,
                "delivery binding belongs to another selected Signal occurrence",
                change,
            ));
        }
        let patch = change.patch();
        let outcome = match bridge.deliver_authoritative_change(
            execution,
            signal_basis,
            dependency_ordinal,
            patch,
        ) {
            Ok(outcome) => outcome,
            Err(denial) => {
                return Err(Denial::new(
                    Kind::Bridge(denial.kind()),
                    denial.detail(),
                    change,
                ));
            }
        };
        Ok(preserve_delivery_authority(outcome, change))
    }
}

pub fn preserve_delivery_authority(
    outcome: worth_runtime_bridge::facade::CorrespondenceDeliveryOutcome,
    change: super::WorthQueryPerformedRelationalProductChange,
) -> super::WorthQueryPerformedRelationalProductChangeDeliveryOutcome {
    use super::WorthQueryPerformedRelationalProductChangeDeliveryOutcome as Outcome;
    use worth_proof::TransitionOutcome;
    match outcome {
        TransitionOutcome::Success(receipt) => Outcome::Success(receipt),
        TransitionOutcome::Denied(posture) => Outcome::Denied { posture, change },
        TransitionOutcome::Deferred(posture) => Outcome::Deferred { posture, change },
        TransitionOutcome::Stale(posture) => Outcome::Stale { posture, change },
        TransitionOutcome::RebindRequired(posture) => Outcome::RebindRequired { posture, change },
        TransitionOutcome::Failed(posture) => Outcome::Failed { posture, change },
    }
}
