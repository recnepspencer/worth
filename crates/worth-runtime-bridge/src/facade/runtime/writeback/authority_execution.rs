use super::authority_loop_resolution::resolve_terminal_writeback_loop_disposition;
use super::*;

impl RuntimeBridge {
    /// Check the native source of a scoped writeback against the target branch.
    pub fn writeback_source_is_on_branch(
        &self,
        request: &TruthWritebackRequest,
        branch: &TruthBranchIdentity,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> bool {
        if !request.is_replay_only()
            && request.async_basis().is_some_and(|basis| {
                !self
                    .observe_async_basis_currency(execution, basis)
                    .is_ok_and(|currency| currency == BridgeAsyncBasisCurrencyOutcome::Current)
            })
        {
            return false;
        }
        self.relational_source().is_some_and(|source| {
            source
                .snapshot_matches_branch(request.source_snapshot(), branch)
                .unwrap_or(false)
        })
    }

    /// Executes writeback authority without supplying upstream feedback context.
    pub fn execute_writeback_authority(
        &self,
        contract: &AdmittedBridgeWritebackContract,
        effect: &BridgeDerivedWritebackEffect,
        idempotence: &BridgeWritebackIdempotenceBasis,
    ) -> Result<(BridgeWritebackAuthorityOutcome, TruthWritebackReceipt), BridgeWritebackError>
    {
        let (_, outcome, receipt) = self.execute_writeback_authority_with_feedback_context(
            contract,
            effect,
            idempotence,
            None,
        )?;
        Ok((
            outcome,
            receipt.expect("authority attempt must return a receipt"),
        ))
    }

    /// Classifies incoming feedback before dispatching an admitted mutation.
    pub fn execute_writeback_authority_with_feedback_context(
        &self,
        contract: &AdmittedBridgeWritebackContract,
        effect: &BridgeDerivedWritebackEffect,
        idempotence: &BridgeWritebackIdempotenceBasis,
        incoming_feedback_context: Option<&BridgeWritebackFeedbackContext>,
    ) -> Result<
        (
            BridgeWritebackLoopPreventionReport,
            BridgeWritebackAuthorityOutcome,
            Option<TruthWritebackReceipt>,
        ),
        BridgeWritebackError,
    > {
        self.execute_writeback_using(
            contract,
            effect,
            idempotence,
            incoming_feedback_context,
            None,
        )
    }

    /// Execute through the caller's scoped commit owner without retaining it.
    pub fn execute_writeback_using(
        &self,
        contract: &AdmittedBridgeWritebackContract,
        effect: &BridgeDerivedWritebackEffect,
        idempotence: &BridgeWritebackIdempotenceBasis,
        incoming_feedback_context: Option<&BridgeWritebackFeedbackContext>,
        authority: Option<&dyn TruthWritebackAuthority>,
    ) -> Result<
        (
            BridgeWritebackLoopPreventionReport,
            BridgeWritebackAuthorityOutcome,
            Option<TruthWritebackReceipt>,
        ),
        BridgeWritebackError,
    > {
        let loop_prevention =
            self.classify_writeback_loop_prevention(effect, idempotence, incoming_feedback_context);
        self.execute_classified_writeback(contract, effect, loop_prevention, authority)
    }

    pub(super) fn execute_classified_writeback(
        &self,
        contract: &AdmittedBridgeWritebackContract,
        effect: &BridgeDerivedWritebackEffect,
        loop_prevention: BridgeWritebackLoopPreventionReport,
        authority: Option<&dyn TruthWritebackAuthority>,
    ) -> Result<
        (
            BridgeWritebackLoopPreventionReport,
            BridgeWritebackAuthorityOutcome,
            Option<TruthWritebackReceipt>,
        ),
        BridgeWritebackError,
    > {
        let idempotence = loop_prevention.idempotence();
        if let Some(outcome) =
            resolve_terminal_writeback_loop_disposition(idempotence, &loop_prevention)?
        {
            return Ok((loop_prevention, outcome, None));
        }

        let receipt =
            self.dispatch_admitted_writeback(contract, effect, &loop_prevention, authority, None)?;
        let outcome = match receipt.outcome_class() {
            BridgeWritebackOutcomeClass::CanonicalNoop => {
                BridgeWritebackAuthorityOutcome::canonical_noop(idempotence)
            }
            BridgeWritebackOutcomeClass::AuthoritativeCommit => {
                BridgeWritebackAuthorityOutcome::authoritative_commit(idempotence, &receipt)
            }
            BridgeWritebackOutcomeClass::Rejected => {
                unreachable!("dispatch rejects failed receipts")
            }
        };
        Ok((loop_prevention, outcome, Some(receipt)))
    }

    pub(crate) fn dispatch_admitted_writeback(
        &self,
        contract: &AdmittedBridgeWritebackContract,
        effect: &BridgeDerivedWritebackEffect,
        loop_prevention: &BridgeWritebackLoopPreventionReport,
        authority: Option<&dyn TruthWritebackAuthority>,
        prior_commit: Option<&str>,
    ) -> Result<TruthWritebackReceipt, BridgeWritebackError> {
        crate::writeback::validate_authority_inputs(
            contract,
            effect,
            loop_prevention.idempotence(),
        )?;
        let request =
            TruthWritebackRequest::from_evidence(contract, effect, loop_prevention, prior_commit);
        self.dispatch_writeback_authority(request, authority)
    }
}
