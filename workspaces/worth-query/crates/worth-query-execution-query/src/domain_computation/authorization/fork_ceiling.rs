//! A fork's live grant ceiling.
//!
//! Inside a fork an authority holds only while all of these hold it too: the
//! fork's origin frontier, live production, and every forker the fork descends
//! from, judged in live production. Each is read again at every decision, so a
//! production revocation restricts the fork at once. Evidence that cannot be
//! established refuses.

use std::sync::Arc;

use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution_runtime::facade::ports::ProductRuntimeInternalPort as _;
use worth_relational::facade::identity::{EntityId, KindId};
use worth_relational::facade::runtime::RelationalRuntime;
use worth_relational::facade::snapshots::{RelationalSnapshotAdmissionDenial, SnapshotHandle};
use worth_runtime_world::facade::ProductBranchObservation;

use crate::domain_computation::authorization::capability_registry::WorthQueryInstalledCapabilityPlan;
use crate::domain_computation::authorization::delegation_admission::WorthQueryCapabilityObservationSource;
use crate::domain_computation::authorization::eligibility::FactFreeCapabilityObservation;
use crate::domain_computation::authorization::retained_capability_request::WorthQueryRetainedCapabilityRequest;
use crate::domain_computation::authorization::{
    WorthQueryOperationAuthorizationDenial, WorthQueryOperationAuthorizationDenialKind as Kind,
    WorthQueryOperationAuthorizationRefusalKind as Refusal, WorthQueryRuntimeTimeSample,
};
use crate::domain_computation::execution_runtime::product_world::GovernedEnvironment;
use crate::domain_computation::primary_graph::exact_basis_access::open_exact_basis_snapshot;
use crate::domain_computation::primary_graph::resolution::fork_ceiling::IdentityBasis;
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime;
use crate::domain_computation::provider_session::WorthQueryGraphWorkSessionIdentity;

type Denial = WorthQueryOperationAuthorizationDenial;

/// The committed bases one decision in a fork is checked against.
pub struct ForkCeiling<'a> {
    environment: Arc<GovernedEnvironment>,
    origin: CeilingBasis<'a>,
    production: CeilingBasis<'a>,
}

/// One basis, held while it is read.
struct CeilingBasis<'a> {
    relational: &'a RelationalRuntime,
    snapshot: SnapshotHandle,
    observation: ProductBranchObservation,
}

impl Drop for CeilingBasis<'_> {
    fn drop(&mut self) {
        let _ = self.relational.snapshots().release_snapshot(&self.snapshot);
    }
}

/// Whose authority is judged, and where.
#[derive(Clone, Copy)]
pub enum CeilingSubject {
    Acting,
    Forker(EntityId),
}

pub fn refused(subject: &str) -> Denial {
    Denial::new(Kind::Refused(Refusal::ForkCeiling), subject)
}

/// Evidence the ceiling needs could not be established, so it refuses.
fn unestablished(cause: &dyn std::fmt::Display, subject: &str) -> Denial {
    refused(&format!("{subject}: {cause}"))
}

/// A basis that cannot be held is no verdict on the authority.
fn unheld(cause: RelationalSnapshotAdmissionDenial, subject: &str) -> Denial {
    let kind = match cause {
        RelationalSnapshotAdmissionDenial::ActiveSnapshotCapacityExhausted {
            maximum_active_snapshots,
        } => Refusal::ActiveSnapshotCapacityExhausted {
            maximum_active_snapshots,
        },
        RelationalSnapshotAdmissionDenial::SnapshotIdentityExhausted => {
            Refusal::SnapshotIdentityExhausted
        }
        cause => return unestablished(&cause, subject),
    };
    Denial::new(Kind::Refused(kind), subject)
}

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    /// The ceiling over the branch `snapshot` reads. `None` is production.
    pub fn fork_ceiling<'a>(
        &self,
        relational: &'a RelationalRuntime,
        snapshot: &SnapshotHandle,
        subject: &str,
    ) -> Result<Option<ForkCeiling<'a>>, Denial> {
        let runtime = &self.runtime.product_runtime;
        let Some(environment) = runtime.environment_of_relational(&snapshot.branch_id().0) else {
            return Ok(None);
        };
        let hold = |observation: ProductBranchObservation| -> Result<CeilingBasis<'a>, Denial> {
            let snapshot =
                open_exact_basis_snapshot(relational, observation.basis().relational_basis())
                    .map_err(|cause| unheld(cause, subject))?;
            Ok(CeilingBasis {
                relational,
                snapshot,
                observation,
            })
        };
        let observations = runtime.owner_ref().observation_port();
        let origin = environment.origin().ok_or_else(|| refused(subject))?;
        let origin = observations
            .observe_product_branch_occurrence(origin)
            .map_err(|cause| unestablished(&cause, subject))?;
        let production = observations
            .observe_root_product_branch()
            .map_err(|cause| unestablished(&cause, subject))?;
        Ok(Some(ForkCeiling {
            environment,
            origin: hold(origin)?,
            production: hold(production)?,
        }))
    }
}

/// One capability observation, as admission just made it on the fork's branch.
pub struct CapabilityCeilingQuestion<'a> {
    pub session: WorthQueryGraphWorkSessionIdentity,
    pub relational: &'a RelationalRuntime,
    pub snapshot: &'a SnapshotHandle,
    pub installed: &'a WorthQueryInstalledCapabilityPlan,
    pub request: &'a WorthQueryRetainedCapabilityRequest,
    pub sample: &'a WorthQueryRuntimeTimeSample,
}

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    /// Require the fork's ceiling, if the branch has one, to hold the same
    /// capability for the same request.
    pub fn require_capability_ceiling(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        question: &CapabilityCeilingQuestion<'_>,
    ) -> Result<(), Denial> {
        let subject = question.installed.contract().name();
        let Some(ceiling) = self.fork_ceiling(question.relational, question.snapshot, subject)?
        else {
            return Ok(());
        };
        let kind = question.installed.principal_kind();
        ceiling.require(execution, self, kind, subject, |snapshot, who| {
            let mut request = question.request.clone();
            if let CeilingSubject::Forker(forker) = who {
                request.principal = forker;
            }
            let observed = FactFreeCapabilityObservation {
                session: question.session,
                relational: question.relational,
                snapshot,
                bridge: self.runtime.authorization.bridge(),
                installed: question.installed,
                request: &request,
                sample: question.sample,
            }
            .observe_active_capability(execution, None, None);
            observed.map(|_decision_is_read_and_dropped| true)
        })
    }
}

impl ForkCeiling<'_> {
    /// Require `permits` of every basis and subject the ceiling names.
    /// `kind` is the principal kind the authority is granted to.
    pub fn require<Schema: ApplicationSchema>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        kind: KindId,
        subject: &str,
        mut permits: impl FnMut(&SnapshotHandle, CeilingSubject) -> Result<bool, Denial>,
    ) -> Result<(), Denial> {
        let mut check = |snapshot: &SnapshotHandle, who| match permits(snapshot, who) {
            Ok(true) => Ok(()),
            Ok(false) => Err(refused(subject)),
            Err(denial) if matches!(denial.kind(), Kind::Stopped(_)) => Err(denial),
            Err(_) => Err(refused(subject)),
        };
        check(&self.origin.snapshot, CeilingSubject::Acting)?;
        check(&self.production.snapshot, CeilingSubject::Acting)?;
        for forker in self.forkers(execution, runtime, kind, subject)? {
            check(&self.production.snapshot, CeilingSubject::Forker(forker))?;
        }
        Ok(())
    }

    /// Every forker, as the principal it still is in live production.
    fn forkers<Schema: ApplicationSchema>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        kind: KindId,
        subject: &str,
    ) -> Result<Vec<EntityId>, Denial> {
        let production = self.production.identities(execution);
        self.environment
            .forkers()
            .iter()
            .map(|forker| {
                production
                    .principal_of_kind(runtime, forker, kind)
                    .map_err(|cause| {
                        Denial::new(super::denial::principal_currentness(cause), subject)
                    })?
                    .ok_or_else(|| refused(subject))
            })
            .collect()
    }

    /// Live production's principals.
    pub fn production_identities<'s>(
        &'s self,
        execution: &'s worth_execution::ExecutionRequest<'s, 's>,
    ) -> IdentityBasis<'s> {
        self.production.identities(execution)
    }

    pub fn environment(&self) -> &GovernedEnvironment {
        &self.environment
    }
}

impl CeilingBasis<'_> {
    fn identities<'s>(
        &'s self,
        execution: &'s worth_execution::ExecutionRequest<'s, 's>,
    ) -> IdentityBasis<'s> {
        IdentityBasis {
            execution,
            relational: self.relational,
            basis: self.observation.basis().relational_basis(),
            snapshot: &self.snapshot,
        }
    }
}
