//! Shared scope access through the program-typed Home.

use std::net::SocketAddr;

use worth_query_declaration::facade::{
    application_operation::{
        ApplicationMutationBinding, ApplicationMutationIntent, ApplicationMutationScopeResolution,
        NoApplicationMutationSource,
    },
    application_query::{
        ApplicationQueryBinding, ApplicationQueryIntent, ApplicationQueryScopeResolution,
    },
    application_schema::{
        ApplicationOperationMarkerIdentity, ApplicationSchemaComposition,
        ApplicationStructuredValueBinding,
    },
    authentication::WorthQueryExternalPrincipalIdentity,
};
use worth_query_execution::facade::primary_graph::WorthQueryApplicationProjection;

use crate::shared_access::{
    RemoteAuthConfig, ScopeAccess, ScopeAccessGrant, ScopeGrantId, SharedAccessDenial,
    WorthQueryRemoteServer, WorthQuerySharedAccessProgram,
};

use super::{Home, InstallableProgram};

impl<Schema, P> Home<P>
where
    Schema: ApplicationSchemaComposition + 'static,
    P: InstallableProgram<Schema = Schema> + WorthQuerySharedAccessProgram<Schema>,
{
    /// Commits a governed read or read-and-watch grant for the collaborator.
    pub fn grant_scope_access(
        &self,
        scope: P::ScopeId,
        principal: WorthQueryExternalPrincipalIdentity,
        access: ScopeAccess,
    ) -> Result<ScopeAccessGrant, SharedAccessDenial>
    where
        <<P::GrantMutationIntent as ApplicationMutationIntent<Schema>>::Binding as ApplicationMutationBinding<Schema>>::Input:
            Clone + Send + Sync,
        <<P::GrantMutationIntent as ApplicationMutationIntent<Schema>>::Binding as ApplicationMutationBinding<Schema>>::ScopeBinding:
            ApplicationMutationScopeResolution<
                Schema,
                <<P::GrantMutationIntent as ApplicationMutationIntent<Schema>>::Binding as ApplicationMutationBinding<Schema>>::PrincipalIdentity,
            >,
        <P::GrantMutationIntent as ApplicationMutationIntent<Schema>>::Binding:
            ApplicationMutationBinding<
                Schema,
                SourceExpectation = NoApplicationMutationSource,
            >,
{
        self.home.grant_scope_access(scope, principal, access)
    }

    /// Revokes a previously issued scope-access grant immediately and durably.
    pub fn revoke_scope_access(&self, grant_id: &ScopeGrantId) -> Result<(), SharedAccessDenial>
    where
        <<P::RevokeMutationIntent as ApplicationMutationIntent<Schema>>::Binding as ApplicationMutationBinding<Schema>>::Input:
            Clone + Send + Sync,
        <<P::RevokeMutationIntent as ApplicationMutationIntent<Schema>>::Binding as ApplicationMutationBinding<Schema>>::ScopeBinding:
            ApplicationMutationScopeResolution<
                Schema,
                <<P::RevokeMutationIntent as ApplicationMutationIntent<Schema>>::Binding as ApplicationMutationBinding<Schema>>::PrincipalIdentity,
            >,
        <P::RevokeMutationIntent as ApplicationMutationIntent<Schema>>::Binding:
            ApplicationMutationBinding<
                Schema,
                SourceExpectation = NoApplicationMutationSource,
            >,
{
        self.home.revoke_scope_access(grant_id)
    }

    /// Binds the Directory Home's authenticated remote service on a loopback address.
    /// See [`WorthQueryRemoteServer`] for the remote protocol.
    pub fn serve_remote(
        &self,
        bind_addr: SocketAddr,
        auth_config: RemoteAuthConfig,
    ) -> Result<WorthQueryRemoteServer<'_, Schema, P>, SharedAccessDenial>
    where
        <<P::QueryIntent as ApplicationQueryIntent<Schema>>::Binding as ApplicationQueryBinding<Schema>>::ScopeBinding:
            ApplicationQueryScopeResolution<
                Schema,
                <<P::QueryIntent as ApplicationQueryIntent<Schema>>::Binding as ApplicationQueryBinding<Schema>>::PrincipalIdentity,
            >,
        <<<P::QueryIntent as ApplicationQueryIntent<Schema>>::Binding as ApplicationQueryBinding<Schema>>::ResultBinding as ApplicationStructuredValueBinding>::Value:
            WorthQueryApplicationProjection<
                Schema,
                <<P::QueryIntent as ApplicationQueryIntent<Schema>>::Binding as ApplicationQueryBinding<Schema>>::Query,
            > + Clone,
        <P::ReadOperation as ApplicationOperationMarkerIdentity<Schema>>::InputBinding:
            ApplicationStructuredValueBinding<Value = P::ReadCapabilityInput>,
        <P::WatchOperation as ApplicationOperationMarkerIdentity<Schema>>::InputBinding:
            ApplicationStructuredValueBinding<Value = P::WatchCapabilityInput>,
{
        self.home.serve_remote(bind_addr, auth_config)
    }
}
