//! Session-retained principal evidence. Every use returns to selected Product admission.
use super::super::resolution::{
    admit_resolution_request, principal_graph, validate_principal_clock, WorthQueryPrincipalResolutionMode,
};
use super::super::resolution_denial::{principal_binding_resolution_denial, resolution_denial};
use super::super::WorthQueryAuthenticatedPrincipal;
use super::WorthQuerySelectedProductOperation;
use std::sync::{Arc, Mutex};
use worth_foundational::facade::{AspectValue, CanonicalTimestamp, FoundationalBranchTarget};
use worth_query_admission::facade::authenticated_principal::{
    WorthQueryAuthenticatedExternalPrincipal, WorthQueryRequestScope,
};
use worth_query_declaration::facade::authentication::WorthQueryExternalPrincipalIdentity;
use worth_query_execution_attempt::facade::domain_computation::primary_graph::authenticated_principal::{
    GlobalPrincipalCurrentness, WorthQueryResolvedPrincipalEvidence,
};
use worth_query_execution_attempt::facade::ports::AuthenticatedPrincipalInternalPort as _;
use worth_query_execution_contracts::facade::{
    WorthQueryPrincipalResolutionDenial, WorthQueryPrincipalResolutionDenialKind,
    WorthQueryPrincipalResolutionRefusalKind as PrincipalRefusal,
};
use worth_query_execution_lineage::facade::ports::PrimaryGraphInternalPort as _;
use worth_query_execution_runtime::facade::ports::{
    ProductBranchLeaseInternalPort as _, ProductRuntimeInternalPort as _,
};
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;
use worth_query_installation::facade::{
    ApplicationIdentityScalarValueBinding, ApplicationSchema, WorthQueryInstalledPrincipalBinding,
};
use worth_relational::facade::history::{BranchId, CommitId};
use worth_relational::facade::publication::CommitTouchPublication;
use worth_runtime_world::facade::ProductBranchIdentity;

#[path = "warm_principal_admission/epoch.rs"]
mod epoch;
use epoch::BranchAdmissionEpoch;

/// The Host retains one slot per session. Only selected Product resolution
/// can populate it or turn the retained evidence into a principal.
#[derive(Default)]
pub struct WarmSessionAdmissionCache {
    entry: Mutex<Option<Arc<Entry>>>,
}

type Listener = dyn Fn(CommitTouchPublication<'_>) + Send + Sync;

struct Entry {
    branch: ProductBranchIdentity,
    subject: WorthQueryExternalPrincipalIdentity,
    schema: [u8; 32],
    observed_unix_nanos: u64,
    valid_until_unix_nanos: u64,
    epoch: Arc<BranchAdmissionEpoch>,
    _subscription: Arc<Listener>,
    evidence: WorthQueryResolvedPrincipalEvidence<AspectValue>,
}

impl Entry {
    fn global_current(&self) -> bool {
        self.evidence
            .global
            .as_ref()
            .is_none_or(GlobalPrincipalCurrentness::revision_is_current)
    }
}

impl<Schema: ApplicationSchema> WorthQuerySelectedProductOperation<'_, Schema> {
    /// Reuses identity resolution for an ordinary standing principal. Each
    /// operation still admits its own scope, policy and publication basis.
    pub fn resolve_warm_session_principal<Binding, Mapping, Principal, Identity, IdentityBinding>(
        &self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        installed: &WorthQueryInstalledPrincipalBinding<
            Schema,
            Binding,
            Mapping,
            Principal,
            Identity,
            IdentityBinding,
        >,
        external: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        scope: &WorthQueryRequestScope,
        cache: &WarmSessionAdmissionCache,
    ) -> Result<
        WorthQueryAuthenticatedPrincipal<Schema, Principal, Identity>,
        WorthQueryPrincipalResolutionDenial,
    >
    where
        IdentityBinding: ApplicationIdentityScalarValueBinding<Value = Identity>,
        Identity: 'static,
    {
        let binding = installed.binding();
        let application = self.application();
        let clock = &application.authorization_clock;
        let execution =
            execution_request_for(phase, &application.product_runtime).map_err(|_| {
                resolution_denial(
                    WorthQueryPrincipalResolutionDenialKind::Refused(
                        PrincipalRefusal::ForeignPhase,
                    ),
                    binding,
                )
            })?;
        let fresh = || {
            self.resolve_authenticated_principal(
                phase,
                installed,
                external,
                scope,
                WorthQueryPrincipalResolutionMode::Ordinary,
            )
        };
        let basis = self.product().relational_basis().descriptor();
        // Fork ceilings depend on separate live branches. Confined credentials
        // also depend on the selected environment's current policy.
        if external.confinement().is_some()
            || application
                .product_runtime
                .environment_of_relational(&basis.branch_id().0)
                .is_some()
        {
            return fresh();
        }
        let FoundationalBranchTarget::Basis(target) = basis.reference().target() else {
            return fresh();
        };
        let Ok(now) = clock.sampler().wall() else {
            return fresh();
        };
        let now = now.unix_nanos();
        let head = CommitId(target.selected_commit_id());
        let branch = self.product().branch_identity();
        let runtime = application.execution().authority_identity();
        let entry = cache.entry.lock().ok().and_then(|entry| entry.clone());
        if let Some(entry) = entry.filter(|entry| {
            entry.evidence.runtime_authority == runtime
                && &entry.branch == branch
                && &entry.subject == external.identity()
                && entry.evidence.binding == binding
                && entry.schema == basis.schema_commitment()
                && external.binding_identity() == installed.binding_identity()
                && &entry.evidence.binding_identity == installed.binding_identity()
                && within_admission_window(
                    entry.observed_unix_nanos,
                    entry.valid_until_unix_nanos,
                    now,
                )
                && entry.epoch.holds_at(head)
                && entry.global_current()
        }) {
            validate_principal_clock(clock.admission_clock(), external.clock(), scope, binding)?;
            admit_resolution_request(scope, binding, external.is_expired())?;
            application
                .execution()
                .installed_packages()
                .validate_principal_binding(installed)
                .map_err(|denial| principal_binding_resolution_denial(denial.kind(), binding))?;
            if let Ok(identity) =
                installed.decode_principal_identity(&entry.evidence.principal_identity)
            {
                let evidence = &entry.evidence;
                let snapshot = self.request_basis().application_basis().snapshot_handle();
                // This compares the selected World head after checking the
                // publication feed. A missing or delayed feed event is a miss.
                if self.warm_session_head_is_current() && entry.global_current() {
                    admit_resolution_request(scope, binding, external.is_expired())?;
                    return Ok(WorthQueryAuthenticatedPrincipal::mint(
                        external,
                        WorthQueryResolvedPrincipalEvidence {
                            principal_entity_id: evidence.principal_entity_id,
                            principal_identity: identity,
                            runtime_authority: runtime,
                            binding_identity: evidence.binding_identity.clone(),
                            binding: evidence.binding.clone(),
                            mapping_entity_id: evidence.mapping_entity_id,
                            target_relation_id: evidence.target_relation_id,
                            freshness: evidence.freshness.clone(),
                            examined_candidate_count: evidence.examined_candidate_count,
                            resolution_snapshot: evidence
                                .global
                                .is_none()
                                .then(|| snapshot.clone()),
                            global: evidence.global.clone(),
                        },
                    ));
                }
            }
        }
        let principal = fresh()?;
        let valid_until = session_boundary(clock.capability_calendar().map(Arc::as_ref), now);
        if let Some(valid_until) = valid_until.filter(|bound| now < *bound)
            && let Ok(identity) = IdentityBinding::encode(principal.principal_identity())
        {
            self.retain_warm_session_principal(
                &execution,
                cache,
                basis.branch_id(),
                head,
                now,
                valid_until,
                &principal,
                identity,
            );
        }
        Ok(principal)
    }

    fn warm_session_head_is_current(&self) -> bool {
        self.application()
            .product_runtime
            .owner_ref()
            .observation_port()
            .while_product_branch_current(self.product().observation(), (), |(), _| ())
            .is_ok()
    }

    #[allow(clippy::too_many_arguments)]
    fn retain_warm_session_principal<Principal, Identity>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        cache: &WarmSessionAdmissionCache,
        branch: &BranchId,
        head: CommitId,
        observed_unix_nanos: u64,
        valid_until_unix_nanos: u64,
        principal: &WorthQueryAuthenticatedPrincipal<Schema, Principal, Identity>,
        identity: AspectValue,
    ) {
        let application = self.application();
        let Ok(graph) = principal_graph(application.execution(), principal.binding()) else {
            return;
        };
        let layout = graph.layout_ref();
        let kinds = layout
            .principal_bindings()
            .flat_map(|(_, binding)| [binding.mapping_kind, binding.principal_kind])
            .chain(
                layout
                    .global_principal_subjects()
                    .map(|(_, subject)| subject.kind),
            )
            .chain(
                application
                    .authorization
                    .capability_plans()
                    .map(|(_, plan)| plan.grant_kind()),
            )
            .collect();
        let mut aspects = application.authorization.path_authority_aspects();
        for (_, binding) in layout.principal_bindings() {
            for field in [
                binding.identity_locator(),
                binding.status_locator(),
                binding.principal_identity_locator(),
            ] {
                aspects.insert(field.aspect().aspect_key().clone());
            }
        }
        let epoch = Arc::new(BranchAdmissionEpoch::new(head, kinds, aspects));
        let observer_epoch = Arc::clone(&epoch);
        let native_branch = branch.clone();
        let subscription: Arc<Listener> = Arc::new(move |publication| {
            if publication.branch() == &native_branch {
                observer_epoch.observe(publication);
            }
        });
        graph
            .integration_handle()
            .with_runtime(execution, |relational| {
                relational
                    .publication()
                    .commit_touches()
                    .listen(&subscription);
            });
        if !self.warm_session_head_is_current() {
            return;
        }
        let entry = Arc::new(Entry {
            branch: self.product().branch_identity().clone(),
            subject: principal.external_identity().clone(),
            schema: self
                .product()
                .relational_basis()
                .descriptor()
                .schema_commitment(),
            observed_unix_nanos,
            valid_until_unix_nanos,
            epoch,
            _subscription: subscription,
            evidence: WorthQueryResolvedPrincipalEvidence {
                principal_entity_id: principal.principal_entity_id(),
                principal_identity: identity,
                runtime_authority: principal.runtime_authority(),
                binding_identity: principal.binding_identity().clone(),
                binding: principal.binding().to_owned(),
                mapping_entity_id: principal.mapping_entity_id(),
                target_relation_id: principal.target_relation_id(),
                freshness: principal.freshness().clone(),
                examined_candidate_count: principal.examined_candidate_count(),
                resolution_snapshot: None,
                global: principal.global_currentness().cloned(),
            },
        });
        if let Ok(mut current) = cache.entry.lock() {
            *current = Some(entry);
        }
    }
}

fn session_boundary(
    calendar: Option<
        &dyn worth_query_execution_contracts::facade::runtime_time::WorthQueryCapabilityCalendar,
    >,
    now_unix_nanos: u64,
) -> Option<u64> {
    let Some(calendar) = calendar else {
        return Some(u64::MAX);
    };
    let instant = CanonicalTimestamp {
        micros_since_unix_epoch: i64::try_from(now_unix_nanos / 1_000).ok()?,
    };
    let exclusive = calendar.exclusive_date_boundary(instant)?;
    u64::try_from(exclusive.micros_since_unix_epoch)
        .ok()?
        .checked_mul(1_000)
}

fn within_admission_window(observed: u64, exclusive_boundary: u64, now: u64) -> bool {
    observed <= now && now < exclusive_boundary
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_window_refuses_at_exact_boundary_and_after_clock_rollback() {
        assert!(within_admission_window(20_000, 30_000, 29_999));
        assert!(!within_admission_window(20_000, 30_000, 30_000));
        assert!(!within_admission_window(20_000, 30_000, 19_999));
    }

    #[test]
    fn opaque_calendar_supplies_no_retention_window() {
        let calendar = |instant: CanonicalTimestamp| Ok(instant.utc_date());
        assert!(session_boundary(Some(&calendar), 20_000).is_none());
    }
}
