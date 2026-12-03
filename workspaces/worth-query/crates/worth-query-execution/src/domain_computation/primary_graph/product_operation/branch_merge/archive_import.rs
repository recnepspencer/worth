//! Admitting an archived source, and authoring its commits again as ordinary
//! governed commits of this Home.
//!
//! Nothing archived is ever installed: each commit's values are staged,
//! validated and published as a change the importing principal makes.

use worth_foundational::facade::{ContentRefId, HomeIncarnationDomain};
use worth_proof::AdmittedReferenceMove;
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_installation::facade::ApplicationSchema;
use worth_relational::facade::content::RelationalContentRecord;
use worth_relational::facade::durability::{
    admit_canonical_commit_content, RelationalAuthoredChange, RelationalCanonicalCommitArtifact,
    RelationalCanonicalCommitArtifactRefusal,
};
use worth_relational::facade::history::CommitId;
use worth_runtime_bridge::facade::BridgeLivePublicationWakes;
use worth_runtime_world::facade::{CompositeRuntimeWorldCommit, ProductBranchObservation};

pub use super::archive_authoring::WorthQueryImportedRecords;
use super::archive_authoring::{author, WorthQueryImportedRecords as Records};
use super::archive_change::portable_change;
use super::decision::judge_change;
use super::disclosure::Projection;
use super::emergency_elevation::ElevationKinds;
use super::records::CommitRecords;
use super::settlement::ChangeContent;
use super::{merging_head, publish_decided, Denial};
use crate::domain_computation::primary_graph::home_world_management::home_world_ports;
use crate::domain_computation::primary_graph::{
    WorthQueryAdvancementPhase, WorthQueryPrimaryGraphApplicationRuntime,
};

/// A commit as the Home that authored it named it.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct WorthQueryArchivedOrigin {
    pub home: HomeIncarnationDomain,
    pub commit: u64,
}

/// One commit as an archive carried it, with the bodies it authored. None is
/// the creation of a branch.
#[derive(Clone, Copy, Debug)]
pub struct WorthQueryTransportedCommit<'a> {
    pub origin: WorthQueryArchivedOrigin,
    pub bodies: &'a [&'a [u8]],
}

/// An archived source whose bodies and content this Home admitted as data.
pub struct WorthQueryAdmittedArchiveSource {
    changes: Vec<Vec<RelationalAuthoredChange>>,
    content: Vec<RelationalContentRecord>,
    root: [u8; 32],
}

impl WorthQueryAdmittedArchiveSource {
    /// The sealed digest of the first authored commit.
    pub const fn root(&self) -> &[u8; 32] {
        &self.root
    }

    /// How many bodies the commit at `index` authored. None is a branch's
    /// creation.
    pub fn bodies(&self, index: usize) -> usize {
        self.changes[index].len()
    }
}

/// Admit every body and content frame before anything moves: each body is whole
/// and authored, each named content is present and intact, and none of the
/// commits is one this Home holds already.
pub fn admit_review_archive_source<'a, Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    phase: &WorthQueryAdvancementPhase<'_>,
    commits: impl Iterator<Item = WorthQueryTransportedCommit<'a>>,
    frames: impl Iterator<Item = (ContentRefId, &'a [u8])>,
) -> Result<WorthQueryAdmittedArchiveSource, Denial> {
    let execution = &phase.checked_execution_request_for(application.product_runtime())?;
    let graph = application.inner.runtime.primary_provider_ref().graph_ref();
    let layout = graph.layout_ref();
    let elevation = ElevationKinds::installed(application);
    let (mut native, mut changes, mut root) = (Vec::new(), Vec::new(), None);
    for commit in commits {
        let mut authored = Vec::with_capacity(commit.bodies.len());
        for body in commit.bodies {
            let readmitted =
                RelationalCanonicalCommitArtifact::readmit(body, execution).map_err(|cause| {
                    match cause {
                        RelationalCanonicalCommitArtifactRefusal::Request(cause) => {
                            Denial::Read(cause)
                        }
                        RelationalCanonicalCommitArtifactRefusal::Content(cause) => {
                            Denial::Content(cause)
                        }
                        _ => Denial::ReviewArchiveForged,
                    }
                })?;
            let sealed = readmitted
                .verified_payload_digest()
                .ok_or(Denial::ReviewArchiveForged)?;
            root.get_or_insert(sealed);
            if holds(application, execution, commit.origin, &sealed)? {
                return Err(Denial::ReviewArchiveHeld);
            }
            let change = graph.with_runtime(execution, |runtime| {
                portable_change(runtime, execution, &layout, &elevation, &readmitted)
            })?;
            authored.push(change);
            native.push(readmitted);
        }
        changes.push(authored);
    }
    let content =
        admit_canonical_commit_content(execution, &native, frames).map_err(Denial::Content)?;
    Ok(WorthQueryAdmittedArchiveSource {
        changes,
        content,
        root: root.ok_or(Denial::ReviewArchiveForged)?,
    })
}

/// Whether this Home retains the very commit `origin` names. Authoring it again
/// would give one event two identities.
fn holds<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    origin: WorthQueryArchivedOrigin,
    sealed: &[u8; 32],
) -> Result<bool, Denial> {
    let port = home_world_ports(application).branch_port();
    let origin = (origin.home, origin.commit);
    let retained = port.archived_commit(execution, origin)?;
    let Some(identity) = retained
        .as_ref()
        .and_then(|retained| retained.commits().next())
        .and_then(CompositeRuntimeWorldCommit::relational_publication_identity)
    else {
        return Ok(false);
    };
    let graph = application.inner.runtime.primary_provider_ref().graph_ref();
    graph.with_runtime(execution, |runtime| {
        let own = runtime
            .durability()
            .canonical_commit_artifact(execution, identity)
            .ok_or(Denial::HistoryUnavailable)?
            .map_err(|_| Denial::HistoryUnavailable)?;
        Ok(own.payload_digest().as_bytes() == sealed)
    })
}

/// Author body `body` of the archived commit at `index` again on `head`, as a
/// merge of `merged` where it was one. Answers the Native commit it published,
/// or `None` for a body that authored nothing this Home records and moved
/// nothing.
pub fn author_archived_commit<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    phase: &WorthQueryAdvancementPhase<'_>,
    scope: &WorthQueryRequestScope,
    (head, merged): (&ProductBranchObservation, Option<&ProductBranchObservation>),
    (source, index, body): (&WorthQueryAdmittedArchiveSource, usize, usize),
    records: &mut Records,
    admitted: &AdmittedReferenceMove,
) -> Result<Option<(CommitId, BridgeLivePublicationWakes)>, Denial> {
    let change = source.changes[index][body].records();
    let execution = &phase.checked_execution_request_for(application.product_runtime())?;
    let provider = application.inner.runtime.primary_provider_ref();
    let batch = provider.graph_ref().with_runtime(execution, |runtime| {
        let none = ElevationKinds::default();
        let open = |observed: &ProductBranchObservation| {
            let basis = observed.basis().relational_basis();
            CommitRecords::open(runtime, execution, &Projection::Whole, &none, basis)
        };
        let (held, merged) = (open(head)?, merged.map(open).transpose()?);
        author(
            records,
            (&held, merged.as_ref()),
            &provider.graph_ref().layout_ref(),
            change,
        )
    })?;
    if batch.is_none() && merged.is_none() {
        return Ok(None);
    }
    let content = ChangeContent::Transported(&source.content);
    let judged = judge_change(application, execution, (head, content), (batch, None), true)?;
    let prepared = judged.map_err(|_| Denial::ReviewArchiveViolatesRule)?;
    let head = match merged {
        Some(merged) => merging_head(head, merged)?,
        None => head.clone(),
    };
    let published = publish_decided(application, phase, scope, head, admitted, prepared)?;
    records.learn(change, &published.created)?;
    let commit = published.created.commit.ok_or(Denial::Unsettled)?;
    Ok(Some((commit, published.wakes)))
}
