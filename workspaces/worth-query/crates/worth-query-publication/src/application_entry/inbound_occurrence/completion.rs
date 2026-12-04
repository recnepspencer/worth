//! Typed host binding from authenticated completion claims to a mutation request.
use std::sync::Arc;
use worth_query_execution::facade::primary_graph::CommitPlan;

use worth_query_admission::facade::authenticated_principal::WorthQueryAuthenticatedExternalPrincipal;
use worth_query_declaration::facade::application_operation::{
    ApplicationMutationBinding, ApplicationMutationIntent, ApplicationMutationScopeResolution,
    NoApplicationMutationSource,
};
use worth_query_declaration::facade::application_schema::ApplicationOperationMarkerIdentity;
use worth_query_execution::facade::application_installation::WorthQueryProgramOwner as _;
use worth_query_execution::facade::primary_graph::{
    WorthQueryApplicationCommitDenial, WorthQueryApplicationCommitOutcome,
    WorthQueryInboundOccurrenceClaims, WorthQueryInboundOccurrenceVerifier,
    WorthQueryInboundVerifierInstallationDenial,
};
use worth_query_execution::publication_boundary::inbound_completion::{
    self, InboundCompletionRequest, InboundDomainPublication, InstalledInboundCompletion,
};
use worth_query_installation::facade::WorthQueryInstalledApplicationOperation;
use worth_query_installation::facade::WorthQueryInstalledApplicationSchema;

use super::*;
use crate::application_entry::mutation::{
    authorization, WorthQueryApplicationMutationOutcome, WorthQueryApplicationMutationRequest,
};

type Key<Schema, Intent> =
    <<Intent as ApplicationMutationIntent<Schema>>::Binding as ApplicationMutationBinding<
        Schema,
    >>::IdempotencyKey;

impl<Schema: ApplicationSchema> WorthQueryApplicationInboundOccurrences<'_, Schema> {
    /// Installs the verifier and the request mapping for the operation named by
    /// the outbox declaration's `on_complete_operation`. The mapping receives
    /// verified claims, the installed schema and current request scope. Resolve
    /// a service principal for this occurrence using those inputs. Returning
    /// `None` permanently rejects the verified message. Its key is scoped to
    /// the accepted message.
    pub fn install_with_completion<Operation, Input, Intent>(
        &self,
        outbox: &WorthQueryInstalledApplicationOperation<Schema, Operation, Input>,
        verifier: Arc<dyn WorthQueryInboundOccurrenceVerifier>,
        map: impl Fn(
                &WorthQueryInstalledApplicationSchema<Schema>,
                &WorthQueryInboundOccurrenceClaims,
                &WorthQueryRequestScope,
            ) -> Option<(
                WorthQueryAuthenticatedExternalPrincipal<Schema>,
                Intent,
                Key<Schema, Intent>,
            )> + Send
            + Sync
            + 'static,
    ) -> Result<WorthQueryInboundVerifierHandle, WorthQueryInboundVerifierInstallationDenial>
    where
        Intent: ApplicationMutationIntent<Schema>,
        Intent::Binding:
            ApplicationMutationBinding<Schema, SourceExpectation = NoApplicationMutationSource>,
        <Intent::Binding as ApplicationMutationBinding<Schema>>::Input: Clone + Send + Sync,
        <Intent::Binding as ApplicationMutationBinding<Schema>>::ScopeBinding:
            ApplicationMutationScopeResolution<
                Schema,
                <Intent::Binding as ApplicationMutationBinding<Schema>>::PrincipalIdentity,
            >,
    {
        let posture = <Intent::Binding as ApplicationMutationBinding<Schema>>::WORKFLOW_POSTURE;
        if posture.is_control()
            || posture.requires_workflow_authority()
            || self
                .application
                .installed_schema()
                .installed_mutation_binding::<Intent::Binding>()
                .is_err()
        {
            return Err(WorthQueryInboundVerifierInstallationDenial::CompletionOperationMismatch);
        }
        let completion = InstalledInboundCompletion::new(
            <Intent::Binding as ApplicationMutationBinding<Schema>>::Operation::IDENTIFIER,
            move |accepted| {
                let Some(application) = accepted
                    .application
                    .downcast_ref::<WorthQueryPrimaryGraphApplicationRuntime<Schema>>(
                ) else {
                    return InboundDomainPublication::Refused;
                };
                let Some((principal, intent, key)) = map(
                    application.installed_schema(),
                    accepted.claims(),
                    accepted.scope,
                ) else {
                    return InboundDomainPublication::Rejected;
                };
                publish_atomic(application, accepted, &principal, intent, &key)
            },
        );
        inbound_completion::install(self.application, outbox, verifier, completion)
    }
}

fn publish_atomic<Schema, Intent>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    accepted: InboundCompletionRequest<'_, '_>,
    principal: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
    intent: Intent,
    key: &Key<Schema, Intent>,
) -> InboundDomainPublication
where
    Schema: ApplicationSchema,
    Intent: ApplicationMutationIntent<Schema>,
    Intent::Binding:
        ApplicationMutationBinding<Schema, SourceExpectation = NoApplicationMutationSource>,
    <Intent::Binding as ApplicationMutationBinding<Schema>>::Input: Clone + Send + Sync,
    <Intent::Binding as ApplicationMutationBinding<Schema>>::ScopeBinding:
        ApplicationMutationScopeResolution<
            Schema,
            <Intent::Binding as ApplicationMutationBinding<Schema>>::PrincipalIdentity,
        >,
{
    let phase = accepted.phase;
    let Ok(execution) = phase.checked_execution_request_for(application.product_runtime()) else {
        return InboundDomainPublication::Refused;
    };
    let Ok(selected) = application.on_branch(accepted.branch).select(phase) else {
        return InboundDomainPublication::Refused;
    };
    let program_owner = if application.requires_application_program::<Intent::Binding>() {
        match application.selected_program_owner(&selected) {
            Ok(owner) if owner.contains_action::<Intent::Binding>() => Some(owner),
            _ => return InboundDomainPublication::Refused,
        }
    } else {
        None
    };
    let allocation = execution.allocation_policy();
    let claims = accepted.claims();
    let request = WorthQueryApplicationMutationRequest::new(
        application,
        principal,
        accepted.scope,
        accepted.branch,
        intent,
    )
    .without_source()
    .idempotency(key)
    .with_transport_idempotency(claims.message_identity, claims.signed_meaning_digest);

    let outcome = request.execute_with_preparation_and_commit(
        phase,
        |request, identities, staged| {
            authorization::prepare_selected(phase, request, identities, staged, &selected)
        },
        |runtime, mut program, binding| {
            if let Err(denial) = accepted.bind(&mut program) {
                return WorthQueryApplicationCommitOutcome::Denied(
                    WorthQueryApplicationCommitDenial::effect_lowering_denied(&denial),
                );
            }
            match program_owner {
                Some(owner) => owner.commit_program_action_in_advancement(
                    phase,
                    program,
                    binding.identities(),
                    |idempotency| binding.extension().apply(idempotency),
                    allocation,
                ),
                None => runtime.compare_and_commit(
                    program,
                    CommitPlan::ordinary(binding.idempotency()).in_advancement(phase),
                    allocation,
                ),
            }
        },
        allocation,
    );

    use WorthQueryApplicationMutationOutcome as Mutation;
    match outcome {
        Ok(Mutation::Committed { receipt, .. }) => InboundDomainPublication::Committed(receipt),
        Ok(Mutation::AlreadyCommitted(receipt)) => {
            InboundDomainPublication::AlreadyCommitted(receipt)
        }
        Ok(Mutation::RecoveredCommitted(receipt)) => {
            InboundDomainPublication::RecoveredCommitted(receipt)
        }
        Ok(Mutation::Commit(outcome)) => InboundDomainPublication::Uncommitted(outcome),
        Ok(Mutation::IdempotencyIntentDrift | Mutation::DomainDenied(_)) => {
            InboundDomainPublication::Rejected
        }
        Err(refusal) if callback_authority_rejected(&refusal) => InboundDomainPublication::Rejected,
        Ok(Mutation::Cancelled | Mutation::DeadlineExceeded) | Err(_) => {
            InboundDomainPublication::Refused
        }
    }
}

fn callback_authority_rejected(
    denial: &crate::application_entry::WorthQueryApplicationRequestMutationDenial,
) -> bool {
    use crate::application_entry::WorthQueryApplicationRequestMutationDenial as Request;
    use worth_query_execution::facade::primary_graph::{
        WorthQueryOperationAuthorizationDenialKind as Authorization,
        WorthQueryOperationAuthorizationRefusalKind as Refusal,
        WorthQueryPrincipalResolutionDenialKind as Principal,
        WorthQueryPrincipalResolutionRefusalKind as PrincipalRefusal,
    };
    match denial {
        Request::PrincipalResolution(cause) => matches!(
            cause.kind(),
            Principal::Refused(
                PrincipalRefusal::UnknownPrincipal
                    | PrincipalRefusal::DisabledPrincipal
                    | PrincipalRefusal::OutsideForkCeiling
                    | PrincipalRefusal::ConfinedPrincipal
                    | PrincipalRefusal::ForeignRuntime
            )
        ),
        Request::Authorization(cause) => matches!(
            cause.kind(),
            Authorization::Refused(
                Refusal::PermissionDenied
                    | Refusal::InvalidOperationInput
                    | Refusal::ForeignRuntime
                    | Refusal::ExplicitDenyRuleMatched
                    | Refusal::ConflictRuleMatched
                    | Refusal::SeparationOfDutyRuleMatched
                    | Refusal::DistinctActorRuleMatched
                    | Refusal::CapabilityGrantMissing
                    | Refusal::CapabilityAuthorizationMissing
                    | Refusal::ScopeMismatch
                    | Refusal::PurposeMismatch
                    | Refusal::CapabilityRequired
                    | Refusal::ElevationRequired
            )
        ),
        _ => false,
    }
}
