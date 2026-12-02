//! A fork's live grant ceiling.
//!
//! Inside a fork an authority holds only while all of these hold it too: the
//! origin frontier of this fork and every ancestor, live production, and every forker the fork descends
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

use crate::domain_computation::authorization::capability_observation::WorthQueryObservedCapabilityDecision;
use crate::domain_computation::authorization::delegation_admission::{
    WorthQueryCapabilityObservationPosture, WorthQueryCapabilityObservationSource,
};
use crate::domain_computation::authorization::eligibility::FactFreeCapabilityObservation;
use crate::domain_computation::authorization::{
    WorthQueryAuthorizationDecisionFact, WorthQueryOperationAuthorizationDenial,
    WorthQueryOperationAuthorizationDenialKind as Kind,
    WorthQueryOperationAuthorizationRefusalKind as Refusal,
};
use crate::domain_computation::execution_runtime::product_world::GovernedEnvironment;
use crate::domain_computation::primary_graph::exact_basis_access::open_exact_basis_snapshot;
use crate::domain_computation::primary_graph::resolution::fork_ceiling::IdentityBasis;
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime;

mod roster;

use roster::{ceiling_roster, CeilingCheck};

type Denial = WorthQueryOperationAuthorizationDenial;

/// The committed bases one decision in a fork is checked against.
pub struct ForkCeiling<'a> {
    environment: Arc<GovernedEnvironment>,
    origins: Vec<CeilingBasis<'a>>,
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
        if environment.origins().is_empty() {
            return Err(refused(subject));
        }
        let origins = environment
            .origins()
            .iter()
            .map(|origin| {
                let observation = observations
                    .observe_product_branch_occurrence(*origin)
                    .map_err(|cause| unestablished(&cause, subject))?;
                hold(observation)
            })
            .collect::<Result<_, _>>()?;
        let production = observations
            .observe_root_product_branch()
            .map_err(|cause| unestablished(&cause, subject))?;
        Ok(Some(ForkCeiling {
            environment,
            origins,
            production: hold(production)?,
        }))
    }
}

/// The ordinary capability observation surface. An observation must pass
/// both its selected basis and every ceiling that governs that basis.
pub(crate) trait GovernedCapabilityObservation:
    WorthQueryCapabilityObservationSource
{
    fn observe_governed_capability<Schema: ApplicationSchema>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        posture: WorthQueryCapabilityObservationPosture,
        grant: Option<EntityId>,
        expected: Option<&WorthQueryAuthorizationDecisionFact>,
    ) -> Result<WorthQueryObservedCapabilityDecision, Denial> {
        let observed = self.observe_local_capability(execution, posture, grant, expected)?;
        let subject = self.installed().contract().name();
        let Some(ceiling) = runtime.fork_ceiling(self.relational(), self.snapshot(), subject)?
        else {
            return Ok(observed);
        };
        ceiling.require(
            execution,
            runtime,
            self.installed().principal_kind(),
            subject,
            |snapshot, who| {
                let mut request = self.request().clone();
                let (posture, grant) = match who {
                    CeilingSubject::Acting => (posture, grant),
                    CeilingSubject::Forker(forker) if forker == request.principal => {
                        // Production already answered for this same principal.
                        return Ok(true);
                    }
                    CeilingSubject::Forker(forker) => {
                        request.principal = forker;
                        (WorthQueryCapabilityObservationPosture::Active, None)
                    }
                };
                FactFreeCapabilityObservation {
                    session: self.session_identity(),
                    relational: self.relational(),
                    snapshot,
                    bridge: self.bridge(),
                    installed: self.installed(),
                    request: &request,
                    sample: self.sample(),
                }
                .observe_local_capability(execution, posture, grant, None)
                .map(|_| true)
            },
        )?;
        Ok(observed)
    }
}

impl<T: WorthQueryCapabilityObservationSource> GovernedCapabilityObservation for T {}

impl ForkCeiling<'_> {
    /// Require `permits` of every basis and subject the verified roster names.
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
        let roster = ceiling_roster(self.origins.len(), self.environment.forkers().len())
            .ok_or_else(|| refused(subject))?;
        let mut forkers = None;
        for judged in roster {
            match judged {
                CeilingCheck::Origin(at) => {
                    check(&self.origins[at].snapshot, CeilingSubject::Acting)?
                }
                CeilingCheck::Production => {
                    check(&self.production.snapshot, CeilingSubject::Acting)?;
                }
                CeilingCheck::Forker(at) => {
                    let forkers = match &mut forkers {
                        Some(forkers) => forkers,
                        None => forkers.insert(self.forkers(execution, runtime, kind, subject)?),
                    };
                    let forker = CeilingSubject::Forker(forkers[at]);
                    check(&self.production.snapshot, forker)?;
                }
            }
        }
        Ok(())
    }

    /// Visits every `(snapshot, commit_id, subject)` ceiling basis that must
    /// also permit an authority granted inside this fork.
    pub fn each_site<Schema: ApplicationSchema>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        kind: KindId,
        subject: &str,
        mut visit: impl FnMut(
            &SnapshotHandle,
            Option<worth_relational::facade::history::CommitId>,
            CeilingSubject,
        ) -> Result<(), Denial>,
    ) -> Result<(), Denial> {
        for origin in &self.origins {
            visit(
                &origin.snapshot,
                origin
                    .observation
                    .basis()
                    .relational_basis()
                    .observation()
                    .commit_id(),
                CeilingSubject::Acting,
            )?;
        }
        let production_commit = self
            .production
            .observation
            .basis()
            .relational_basis()
            .observation()
            .commit_id();
        visit(
            &self.production.snapshot,
            production_commit,
            CeilingSubject::Acting,
        )?;
        for forker in self.forkers(execution, runtime, kind, subject)? {
            visit(
                &self.production.snapshot,
                production_commit,
                CeilingSubject::Forker(forker),
            )?;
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
