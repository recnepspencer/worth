//! An installed principal registry changes one global publication at a time.
mod contract;
mod mutation;

use super::{
    action::FieldOf, authorization::AuthorizedScope, GlobalAction, GlobalQueryApplication,
    GlobalQueryDenial,
};
use worth_execution::ExecutionRequest;
use worth_foundational::facade::AspectValue;
use worth_query_declaration::facade::{
    application_operation::ApplicationMutationBinding,
    application_schema::{
        fragment::{Fragment, Global, RecordSelection},
        ApplicationOperationRef, ApplicationRelationRef, ApplicationScalarValueBinding,
        ApplicationSchema,
    },
    authentication::{
        WorthQueryExternalPrincipalIdentity, WorthQueryExternalPrincipalIdentityBinding,
    },
};
use worth_query_execution_contracts::facade::{
    WorthQueryPrincipalResolutionDenialKind, WorthQueryPrincipalResolutionRefusalKind,
};
use worth_query_execution_query::facade::domain_computation::primary_graph::resolution::{
    lookup_global_registry_account, lookup_global_registry_directory,
    AdmittedPrincipalResolutionStop, GlobalRegistryAccount,
};
use worth_relational::facade::transactions::WorkerIntentBatch;
use worth_runtime_world::facade::GlobalRelationalRead;

/// Why an authorized principal registry change was refused.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryPrincipalRegistryRefusal {
    /// An account already maps this external identity.
    IdentityAlreadyOnboarded,
    /// A principal already holds this principal identity.
    PrincipalIdentityTaken,
    /// No account in the directory maps this external identity.
    IdentityNotOnboarded,
    /// The identity is too long to key its account and principal.
    InvalidAccountKey,
}

worth_query_admission::query_denial_report!(
    WorthQueryPrincipalRegistryRefusal, "query.host.principal_registry", "The principal registry refused the request.",
    match {
        Self::IdentityAlreadyOnboarded | Self::PrincipalIdentityTaken => (Conflict),
        Self::IdentityNotOnboarded => (NotFound),
        Self::InvalidAccountKey => (InvalidInput),
    }
);

pub(super) struct RegistryChange {
    directory_relation: &'static str,
    external: WorthQueryExternalPrincipalIdentity,
    mutation: RegistryMutation,
}

enum RegistryMutation {
    Onboard(AspectValue),
    SetStatus(bool),
}

impl<S: ApplicationSchema> GlobalQueryApplication<S> {
    /// Stages registry creation under the installed global operation.
    #[doc(hidden)]
    pub fn onboard_principal<B, R>(
        &self,
        input: B::Input,
        scope: B::ScopeBinding,
        directory: ApplicationRelationRef<
            S,
            R,
            B::Principal,
            <FieldOf<S, B> as RecordSelection>::Entity,
        >,
        external: WorthQueryExternalPrincipalIdentity,
        identity: B::PrincipalIdentity,
    ) -> Result<GlobalAction<S, B>, GlobalQueryDenial>
    where
        B: ApplicationMutationBinding<S>,
        <FieldOf<S, B> as RecordSelection>::Fragment: Fragment<Truth = Global>,
    {
        let identity = B::PrincipalIdentityBinding::encode(&identity)
            .map_err(GlobalQueryDenial::AuthorizationIdentityEncode)?;
        self.registry_action::<B>(
            input,
            scope,
            RegistryChange {
                directory_relation: directory.name(),
                external,
                mutation: RegistryMutation::Onboard(identity),
            },
        )
    }

    /// Stages a status change under the installed global operation.
    #[doc(hidden)]
    pub fn set_principal_status<B, R>(
        &self,
        input: B::Input,
        scope: B::ScopeBinding,
        directory: ApplicationRelationRef<
            S,
            R,
            B::Principal,
            <FieldOf<S, B> as RecordSelection>::Entity,
        >,
        external: WorthQueryExternalPrincipalIdentity,
        enabled: bool,
    ) -> Result<GlobalAction<S, B>, GlobalQueryDenial>
    where
        B: ApplicationMutationBinding<S>,
        <FieldOf<S, B> as RecordSelection>::Fragment: Fragment<Truth = Global>,
    {
        self.registry_action::<B>(
            input,
            scope,
            RegistryChange {
                directory_relation: directory.name(),
                external,
                mutation: RegistryMutation::SetStatus(enabled),
            },
        )
    }

    fn registry_action<B: ApplicationMutationBinding<S>>(
        &self,
        input: B::Input,
        scope: B::ScopeBinding,
        change: RegistryChange,
    ) -> Result<GlobalAction<S, B>, GlobalQueryDenial> {
        let operation = ApplicationOperationRef::<S, B::Operation, B::Input>::from_declaration();
        let intent = self
            .installation
            .schema
            .operation(operation)
            .input(input)
            .build()
            .map_err(|_| GlobalQueryDenial::ForeignOperation)?;
        Ok(GlobalAction::registry(intent, scope, change))
    }

    pub(super) fn stage_registry<B: ApplicationMutationBinding<S>>(
        &self,
        request: &ExecutionRequest<'_, '_>,
        selected: &GlobalRelationalRead<'_>,
        operation: &str,
        directory: AuthorizedScope,
        change: RegistryChange,
    ) -> Result<WorkerIntentBatch, GlobalQueryDenial> {
        use GlobalQueryDenial as Denial;
        use WorthQueryPrincipalRegistryRefusal as Refusal;
        let registry = self.registry_contract::<B>(directory.kind, &change)?;
        let external = WorthQueryExternalPrincipalIdentityBinding::encode(&change.external)
            .map_err(Denial::AuthorizationIdentityEncode)?;
        let account =
            match lookup_global_registry_account(request, selected, registry.binding, &external) {
                Ok(account) => Some(account),
                Err(stop)
                    if lookup_refused(
                        &stop,
                        WorthQueryPrincipalResolutionRefusalKind::UnknownPrincipal,
                    ) =>
                {
                    None
                }
                Err(stop) => return Err(Denial::RegistryLookup(stop)),
            };
        let batch = WorkerIntentBatch::new(operation);
        match change.mutation {
            RegistryMutation::Onboard(identity) => {
                if account.is_some() {
                    return Err(Denial::Registry(Refusal::IdentityAlreadyOnboarded));
                }
                let key =
                    super::super::super::WorthQueryApplicationEntityKey::<S, B::Principal>::new(
                        change.external.portable_text(),
                    )
                    .map_err(|_| Denial::Registry(Refusal::InvalidAccountKey))?;
                registry.require_fresh_principal(request, selected, &identity)?;
                Ok(registry.onboard(
                    batch,
                    key.into_string(),
                    external,
                    identity,
                    directory.entity,
                ))
            }
            RegistryMutation::SetStatus(enabled) => {
                let refused = || Denial::Registry(Refusal::IdentityNotOnboarded);
                let GlobalRegistryAccount { mapping, principal } = account.ok_or_else(refused)?;
                let enrolled = lookup_global_registry_directory(
                    request,
                    selected,
                    principal,
                    registry.membership,
                )
                .map_err(|stop| {
                    if lookup_refused(
                        &stop,
                        WorthQueryPrincipalResolutionRefusalKind::MissingPrincipalTarget,
                    ) {
                        refused()
                    } else {
                        Denial::RegistryLookup(stop)
                    }
                })?;
                if enrolled != directory.entity {
                    return Err(refused());
                }
                Ok(registry.set_status(batch, mapping, enabled))
            }
        }
    }
}

fn lookup_refused(
    stop: &AdmittedPrincipalResolutionStop,
    expected: WorthQueryPrincipalResolutionRefusalKind,
) -> bool {
    matches!(
        stop,
        AdmittedPrincipalResolutionStop::Semantic(WorthQueryPrincipalResolutionDenialKind::Refused(
            refused
        )) if *refused == expected,
    )
}
