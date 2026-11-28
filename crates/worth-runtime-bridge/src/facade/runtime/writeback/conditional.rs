//! Lower a genuine conditional evaluation through the same writeback policy as
//! other derived effects.
use super::*;

#[derive(Clone, Debug)]
pub struct BridgeConditionalWritebackSource {
    pub(crate) snapshot: TruthSnapshotIdentity,
    pub(crate) evaluation: Arc<str>,
    pub(crate) lease: Option<Arc<RelationalBridgeObservationLease>>,
}

impl BridgeConditionalWritebackSource {
    pub fn retain_source(&mut self, source: &Arc<RelationalBridgeObservationLease>) -> bool {
        if source.snapshot_identity() != &self.snapshot {
            return false;
        }
        self.lease = Some(source.clone());
        true
    }
}

pub struct PreparedBridgeConditionalWriteback {
    contract: AdmittedBridgeWritebackContract,
    effect: BridgeDerivedWritebackEffect,
    idempotence: BridgeWritebackIdempotenceBasis,
    _source: BridgeConditionalWritebackSource,
}

pub struct BridgeConditionalWritebackReceipt {
    pub loop_prevention: BridgeWritebackLoopPreventionReport,
    pub outcome: BridgeWritebackAuthorityOutcome,
    pub authority: Option<TruthWritebackReceipt>,
}

impl BridgeConditionalWritebackReceipt {
    pub fn feedback_context(&self) -> Option<BridgeWritebackFeedbackContext> {
        self.authority
            .as_ref()
            .filter(|receipt| {
                receipt.outcome_class() == BridgeWritebackOutcomeClass::AuthoritativeCommit
            })
            .map(|_| {
                BridgeWritebackFeedbackContext::from_provenance(
                    self.loop_prevention.current_feedback_provenance(),
                )
            })
    }
}

impl RuntimeBridge {
    pub fn prepare_conditional_writeback(
        &self,
        source: &BridgeConditionalWritebackSource,
        intent: BridgeWritebackEffectIntent,
        idempotence_class: BridgeWritebackIdempotenceClass,
    ) -> Result<PreparedBridgeConditionalWriteback, BridgeWritebackError> {
        let lease = source.lease.as_ref().ok_or_else(|| {
            BridgeWritebackError::new(
                BridgeWritebackErrorKind::StaleTruthBasis,
                "conditional writeback requires native source custody",
            )
        })?;
        let commit = (self.snapshot_read_source.as_ref() as &dyn std::any::Any)
            .downcast_ref::<RuntimeBridgeRelationalSource>()
            .and_then(|source_adapter| {
                source_adapter.writeback_snapshot_commit(lease.snapshot_identity())
            })
            .ok_or_else(|| {
                BridgeWritebackError::new(
                    BridgeWritebackErrorKind::StaleTruthBasis,
                    "conditional writeback requires a retained committed native snapshot",
                )
            })?;
        let policy = self
            .admit_policy_declaration(BridgePolicyDeclaration::new(
                BridgePolicyDeclarationIdentity::admit_bridge_owned("conditional-writeback"),
                BridgeRequestKind::Authoritative,
                BridgeExecutionPolicyClass::DeterministicCanonical,
                self.policy.diagnostics_tier(),
                false,
                false,
            ))
            .map_err(|denial| {
                BridgeWritebackError::new(BridgeWritebackErrorKind::PolicyRejected, denial.detail())
            })?;
        let lowered = self.lower_admitted_policy(&policy);
        let (family, strategy) = match intent.effect_class() {
            BridgeWritebackEffectClass::ProjectedStateDiff => (
                BridgeWritebackFamilyKind::ProjectedStateDiff,
                BridgeWritebackStrategyClass::ProjectedStateDiffReconciliation,
            ),
            BridgeWritebackEffectClass::AspectReconciliation => (
                BridgeWritebackFamilyKind::AspectReconciliation,
                BridgeWritebackStrategyClass::AspectReconciliationCommit,
            ),
        };
        let contract = self.admit_scoped_writeback_declaration(
            BridgeWritebackDeclaration::writeback_capable(
                BridgeWritebackDeclarationIdentity::admit_bridge_owned("conditional-writeback"),
                BridgeRequestKind::Authoritative,
                family,
                intent.effect_class(),
                strategy,
                idempotence_class,
            ),
            &lowered,
        )?;
        let identity = format!("conditional-writeback:{}", source.evaluation);
        let causality = BridgeWritebackNativeCausalityInputs::new(
            BridgeWritebackCausalityIdentity::admit_bridge_owned(identity.clone()),
            commit,
            BridgeRouteIdentity::admit_bridge_owned(identity.clone()),
            source.snapshot,
            source.snapshot,
        );
        let effect = self.lower_writeback_effect(
            &contract,
            &causality,
            BridgeWritebackEffectIdentity::admit_bridge_owned(identity.clone()),
            intent,
        );
        let idempotence = self.classify_writeback_idempotence(
            &effect,
            &lowered,
            &BridgeWritebackAuthoritativeStateBasis::from_effect(&effect),
            BridgeWritebackIdempotenceIdentity::admit_bridge_owned(identity),
            idempotence_class,
        );
        Ok(PreparedBridgeConditionalWriteback {
            contract,
            effect,
            idempotence,
            _source: source.clone(),
        })
    }

    pub fn commit_conditional_writeback(
        &self,
        prepared: &PreparedBridgeConditionalWriteback,
        feedback: Option<&BridgeWritebackFeedbackContext>,
        authority: &dyn TruthWritebackAuthority,
    ) -> Result<BridgeConditionalWritebackReceipt, BridgeWritebackError> {
        let (loop_prevention, outcome, authority) = self.execute_writeback_using(
            &prepared.contract,
            &prepared.effect,
            &prepared.idempotence,
            feedback,
            Some(authority),
        )?;
        Ok(BridgeConditionalWritebackReceipt {
            loop_prevention,
            outcome,
            authority,
        })
    }
}
