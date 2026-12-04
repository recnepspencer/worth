//! Owner-side capability grant, revocation, and remote hosting on `WorthQueryApplicationHome`.

use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::net::SocketAddr;
use std::time::Duration;

use sha2::{Digest, Sha256};
use worth_query_admission::facade::authenticated_principal::{
    WorthQueryAdmissionClock, WorthQueryCancellationSource, WorthQueryRequestScope,
};
use worth_query_declaration::facade::{
    application_operation::{
        ApplicationMutationBinding, ApplicationMutationIntent, ApplicationMutationScopeResolution,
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
use worth_query_execution::facade::{
    primary_graph::WorthQueryApplicationProjection, runtime::ExecutionAllocationPolicy,
};
use worth_query_publication::facade::application_entry::{
    WorthQueryApplicationMutationOutcome, WorthQueryApplicationRequestExt,
};

use crate::application_home::WorthQueryApplicationHome;

use super::auth::RemoteAuthConfig;
use super::binding::{RemoteWatchContext, WorthQuerySharedAccessProgram};
use super::denial::SharedAccessDenial;
use super::server::WorthQueryRemoteServer;
use super::types::{CommittedGrantReceipt, ScopeAccess, ScopeAccessGrant, ScopeGrantId};

const OWNER_OPERATION_DEADLINE_SECS: u64 = 30;
#[derive(Default)]
pub(crate) struct ScopeAccessSequence {
    memory_namespace: Option<[u8; 16]>,
    next: u64,
}

impl<Schema, Program> WorthQueryApplicationHome<Schema, Program> {
    fn next_scope_access_occurrence(&self) -> Result<([u8; 16], u64, u64), SharedAccessDenial> {
        let mut sequence = self
            .scope_access_sequence
            .lock()
            .map_err(|_| SharedAccessDenial::HostUnavailable)?;
        let (namespace, incarnation) = match (self.home_identity(), self.home_incarnation()) {
            (Some(home), Some(incarnation)) => (home.bytes(), incarnation.get()),
            _ => {
                let namespace = *sequence
                    .memory_namespace
                    .get_or_insert_with(memory_namespace);
                (namespace, 0)
            }
        };
        let next = sequence
            .next
            .checked_add(1)
            .ok_or(SharedAccessDenial::HostUnavailable)?;
        sequence.next = next;
        Ok((namespace, incarnation, next))
    }
}

/// Grants, revokes and serves the Home's installed shared access contract.
pub struct HomeSharedAccess<'home, Schema, Program> {
    home: &'home WorthQueryApplicationHome<Schema, Program>,
}

impl<Schema, Program> WorthQueryApplicationHome<Schema, Program>
where
    Schema: ApplicationSchemaComposition + 'static,
    Program: WorthQuerySharedAccessProgram<Schema>,
{
    pub fn shared_access(&self) -> HomeSharedAccess<'_, Schema, Program> {
        HomeSharedAccess { home: self }
    }
}

impl<'home, Schema, Program> HomeSharedAccess<'home, Schema, Program>
where
    Schema: ApplicationSchemaComposition + 'static,
    Program: WorthQuerySharedAccessProgram<Schema>,
{
    /// Grants a collaborator governed read (or read+watch) capability strictly for `scope`.
    ///
    /// Executes the program's declared grant mutation directly through WORTH's own
    /// mutation runtime and refuses unless a genuine published commit receipt with
    /// non-zero durable record changes is produced.
    pub fn grant_scope_access(
        &self,
        scope: Program::ScopeId,
        principal: WorthQueryExternalPrincipalIdentity,
        access: ScopeAccess,
    ) -> Result<ScopeAccessGrant, SharedAccessDenial>
    where
        <<Program::GrantMutationIntent as ApplicationMutationIntent<Schema>>::Binding as ApplicationMutationBinding<Schema>>::Input:
            Clone + Send + Sync,
        <<Program::GrantMutationIntent as ApplicationMutationIntent<Schema>>::Binding as ApplicationMutationBinding<Schema>>::ScopeBinding:
            ApplicationMutationScopeResolution<
                Schema,
                <<Program::GrantMutationIntent as ApplicationMutationIntent<Schema>>::Binding as ApplicationMutationBinding<Schema>>::PrincipalIdentity,
            >,
        <Program::GrantMutationIntent as ApplicationMutationIntent<Schema>>::Binding:
            ApplicationMutationBinding<
                Schema,
                SourceExpectation = worth_query_declaration::facade::application_operation::NoApplicationMutationSource,
            >,
{
        let scope_key = Program::scope_key(&scope);
        let home_identity = self.home.home_identity();
        let home_incarnation = self.home.home_incarnation();
        let (namespace, incarnation, seq) = self.home.next_scope_access_occurrence()?;
        let grant_id = derive_grant_id(namespace, incarnation, seq, &scope_key, &principal)?;
        let (_cancel, request_scope) =
            owner_request_scope(self.home.graph_runtime().runtime_clock().admission_clock());
        let owner = Program::authenticate_owner(
            self.home.graph_runtime().installed_schema(),
            &request_scope,
        )?;
        let watch_ctx = RemoteWatchContext {
            grant_id: &grant_id,
            scope: &scope,
            collaborator: &principal,
            access,
        };
        let intent = Program::build_grant_mutation_intent(&watch_ctx)?;
        let key = Program::grant_idempotency_key(&grant_id, seq);
        let committed_record_changes =
            self.execute_grant_mutation(&owner, &request_scope, intent, &key)?;
        Ok(ScopeAccessGrant::from_committed(CommittedGrantReceipt {
            id: grant_id,
            scope_key,
            principal,
            access,
            home_identity,
            home_incarnation,
            committed_record_changes,
        }))
    }

    fn execute_grant_mutation(
        &self,
        owner: &worth_query_admission::facade::authenticated_principal::WorthQueryAuthenticatedExternalPrincipal<Schema>,
        request_scope: &WorthQueryRequestScope,
        intent: Program::GrantMutationIntent,
        key: &<<Program::GrantMutationIntent as ApplicationMutationIntent<Schema>>::Binding as ApplicationMutationBinding<Schema>>::IdempotencyKey,
    ) -> Result<usize, SharedAccessDenial>
    where
        <<Program::GrantMutationIntent as ApplicationMutationIntent<Schema>>::Binding as ApplicationMutationBinding<Schema>>::Input:
            Clone + Send + Sync,
        <<Program::GrantMutationIntent as ApplicationMutationIntent<Schema>>::Binding as ApplicationMutationBinding<Schema>>::ScopeBinding:
            ApplicationMutationScopeResolution<
                Schema,
                <<Program::GrantMutationIntent as ApplicationMutationIntent<Schema>>::Binding as ApplicationMutationBinding<Schema>>::PrincipalIdentity,
            >,
        <Program::GrantMutationIntent as ApplicationMutationIntent<Schema>>::Binding:
            ApplicationMutationBinding<
                Schema,
                SourceExpectation = worth_query_declaration::facade::application_operation::NoApplicationMutationSource,
            >,
{
        let graph = self.home.graph_runtime();
        let policy =
            crate::session::lease::default_session_policy(graph.installed_execution_policy());
        let lease = crate::session::lease::open_policy_lease(graph, policy, request_scope)
            .map_err(SharedAccessDenial::GrantMutationStopped)?;
        let outcome = self
            .home
            .runtime()
            .request(owner, request_scope)
            .advanced()
            .mutate(intent)
            .without_source()
            .idempotency(key)
            .execute_in_program(
                self.home.runtime(),
                ExecutionAllocationPolicy::Execution(&lease),
            )
            .map_err(|cause| SharedAccessDenial::GrantMutationAdmission(Box::new(cause)))?;
        require_committed_changes(outcome)
    }

    /// Revokes a previously issued scope-access grant immediately and durably.
    ///
    /// Executes the program's declared revocation mutation directly through WORTH's
    /// mutation runtime and refuses unless a genuine published commit receipt with
    /// non-zero durable record changes is produced.
    pub fn revoke_scope_access(&self, grant_id: &ScopeGrantId) -> Result<(), SharedAccessDenial>
    where
        <<Program::RevokeMutationIntent as ApplicationMutationIntent<Schema>>::Binding as ApplicationMutationBinding<Schema>>::Input:
            Clone + Send + Sync,
        <<Program::RevokeMutationIntent as ApplicationMutationIntent<Schema>>::Binding as ApplicationMutationBinding<Schema>>::ScopeBinding:
            ApplicationMutationScopeResolution<
                Schema,
                <<Program::RevokeMutationIntent as ApplicationMutationIntent<Schema>>::Binding as ApplicationMutationBinding<Schema>>::PrincipalIdentity,
            >,
        <Program::RevokeMutationIntent as ApplicationMutationIntent<Schema>>::Binding:
            ApplicationMutationBinding<
                Schema,
                SourceExpectation = worth_query_declaration::facade::application_operation::NoApplicationMutationSource,
            >,
{
        let (namespace, incarnation, seq) = self.home.next_scope_access_occurrence()?;
        let mut operation = Sha256::new();
        operation.update(b"worth.shared_access.revoke.v1\0");
        operation.update(namespace);
        operation.update(incarnation.to_be_bytes());
        operation.update(seq.to_be_bytes());
        let digest: [u8; 32] = operation.finalize().into();
        let seq = u64::from_be_bytes(std::array::from_fn(|index| digest[index]));
        let (_cancel, request_scope) =
            owner_request_scope(self.home.graph_runtime().runtime_clock().admission_clock());
        let owner = Program::authenticate_owner(
            self.home.graph_runtime().installed_schema(),
            &request_scope,
        )?;
        let intent = Program::build_revoke_mutation_intent(grant_id)?;
        let key = Program::revoke_idempotency_key(grant_id, seq);
        let graph = self.home.graph_runtime();
        let policy =
            crate::session::lease::default_session_policy(graph.installed_execution_policy());
        let lease = crate::session::lease::open_policy_lease(graph, policy, &request_scope)
            .map_err(SharedAccessDenial::GrantMutationStopped)?;
        let outcome = self
            .home
            .runtime()
            .request(&owner, &request_scope)
            .advanced()
            .mutate(intent)
            .without_source()
            .idempotency(&key)
            .execute_in_program(
                self.home.runtime(),
                ExecutionAllocationPolicy::Execution(&lease),
            )
            .map_err(|cause| SharedAccessDenial::GrantMutationAdmission(Box::new(cause)))?;
        let _ = require_committed_changes(outcome)?;
        Ok(())
    }

    /// Binds a single-owner authenticated remote server backed exclusively by this Directory Home.
    ///
    /// Direct TCP binding is strictly loopback-only (`127.0.0.1` / `::1`) because frames carry
    /// reusable bearer tokens and row payloads without transport encryption. For cross-host
    /// deployment, tunnel loopback over an authenticated encrypted channel (TLS/mTLS, Tailscale,
    /// or SSH) or drive `WorthQueryRemoteServer::handle_frame` over an encrypted transport.
    pub fn serve_remote(
        &self,
        bind_addr: SocketAddr,
        auth_config: RemoteAuthConfig,
    ) -> Result<WorthQueryRemoteServer<'home, Schema, Program>, SharedAccessDenial>
    where
        <<Program::QueryIntent as ApplicationQueryIntent<Schema>>::Binding as ApplicationQueryBinding<Schema>>::ScopeBinding:
            ApplicationQueryScopeResolution<
                Schema,
                <<Program::QueryIntent as ApplicationQueryIntent<Schema>>::Binding as ApplicationQueryBinding<Schema>>::PrincipalIdentity,
            >,
        <<<Program::QueryIntent as ApplicationQueryIntent<Schema>>::Binding as ApplicationQueryBinding<Schema>>::ResultBinding as ApplicationStructuredValueBinding>::Value:
            WorthQueryApplicationProjection<
                Schema,
                <<Program::QueryIntent as ApplicationQueryIntent<Schema>>::Binding as ApplicationQueryBinding<Schema>>::Query,
            > + Clone,
        <Program::ReadOperation as ApplicationOperationMarkerIdentity<Schema>>::InputBinding:
            ApplicationStructuredValueBinding<Value = Program::ReadCapabilityInput>,
        <Program::WatchOperation as ApplicationOperationMarkerIdentity<Schema>>::InputBinding:
            ApplicationStructuredValueBinding<Value = Program::WatchCapabilityInput>,
{
        WorthQueryRemoteServer::bind(self.home, bind_addr, auth_config)
    }
}

fn owner_request_scope(
    clock: &WorthQueryAdmissionClock,
) -> (WorthQueryCancellationSource, WorthQueryRequestScope) {
    let cancellation = WorthQueryCancellationSource::new();
    let scope = WorthQueryRequestScope::new(
        Some(clock.now() + Duration::from_secs(OWNER_OPERATION_DEADLINE_SECS)),
        cancellation.token(),
        clock.clone(),
    );
    (cancellation, scope)
}

fn require_committed_changes<Denial, ResultVal>(
    outcome: WorthQueryApplicationMutationOutcome<Denial, ResultVal>,
) -> Result<usize, SharedAccessDenial> {
    match outcome {
        WorthQueryApplicationMutationOutcome::Committed { receipt, .. } => {
            let changed = receipt.changed_record_count();
            if changed == 0 {
                return Err(SharedAccessDenial::GrantMutationRefused(
                    "grant mutation committed without changing any durable graph record".to_owned(),
                ));
            }
            Ok(changed)
        }
        WorthQueryApplicationMutationOutcome::AlreadyCommitted(_) => Err(
            SharedAccessDenial::GrantMutationRefused("mutation already committed".to_owned()),
        ),
        WorthQueryApplicationMutationOutcome::RecoveredCommitted(_) => {
            Err(SharedAccessDenial::GrantMutationRefused(
                "mutation recovered without fresh commit".to_owned(),
            ))
        }
        WorthQueryApplicationMutationOutcome::IdempotencyIntentDrift => Err(
            SharedAccessDenial::GrantMutationRefused("idempotency intent drift".to_owned()),
        ),
        WorthQueryApplicationMutationOutcome::DomainDenied(_) => Err(
            SharedAccessDenial::GrantMutationRefused("domain denied grant mutation".to_owned()),
        ),
        WorthQueryApplicationMutationOutcome::Cancelled => Err(
            SharedAccessDenial::GrantMutationRefused("grant mutation cancelled".to_owned()),
        ),
        WorthQueryApplicationMutationOutcome::DeadlineExceeded => Err(
            SharedAccessDenial::GrantMutationRefused("grant mutation deadline exceeded".to_owned()),
        ),
        WorthQueryApplicationMutationOutcome::Commit(_) => {
            Err(SharedAccessDenial::GrantMutationRefused(
                "grant mutation did not publish commit".to_owned(),
            ))
        }
    }
}

// This is an opaque occurrence namespace for public IDs. It is never
// a credential or a source of authorization.
fn memory_namespace() -> [u8; 16] {
    let mut namespace = [0; 16];
    for (index, chunk) in namespace.as_chunks_mut::<8>().0.iter_mut().enumerate() {
        let seed = RandomState::new().hash_one(("worth.shared-access.memory", index));
        chunk.copy_from_slice(&seed.to_be_bytes());
    }
    namespace
}

fn derive_grant_id(
    namespace: [u8; 16],
    incarnation: u64,
    seq: u64,
    scope_key: &str,
    principal: &WorthQueryExternalPrincipalIdentity,
) -> Result<ScopeGrantId, SharedAccessDenial> {
    let mut hasher = Sha256::new();
    hasher.update(b"worth.shared_access.grant_id.v1\0");
    hasher.update(namespace);
    hasher.update(incarnation.to_be_bytes());
    hasher.update(seq.to_be_bytes());
    hasher.update(scope_key.as_bytes());
    hasher.update(b"\0");
    hasher.update(principal.issuer().as_bytes());
    hasher.update(b"\0");
    hasher.update(principal.subject().as_bytes());
    let digest: [u8; 32] = hasher.finalize().into();
    let fingerprint = encode_hex(&digest[..8]);
    let namespace = encode_hex(&namespace);
    ScopeGrantId::parse(format!(
        "grant-{namespace}-{incarnation}-{seq}-{fingerprint}"
    ))
}

fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}
