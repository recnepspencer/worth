//! Freeze the checked delta, settled outputs and dependencies off the writer
//! lock. Publication validates the evidence without rerunning the action.

use std::collections::BTreeSet;
use std::sync::Arc;

use worth_exec::{issue_root_work, uncancellable_token, ExecutionRequestPolicy, Work};
use worth_id::{usize_to_u64, BranchId, CommitId};
use worth_store::BlobStore;
use worth_value::BlobRef;

use super::authorized::{authorize, Restamp};
use super::probes::IndexProbe;
use super::record::{Advance, CommitRecord, RootDelta};
use super::settle::settle_derived;
use super::stages::{check_effect_posture, CommitStage};
use super::tx::Tx;
use crate::derived::{DerivedReport, Target};
use crate::git::{BranchRef, Snapshot};
use crate::lifecycle::Holder;
use crate::naming::settle_postures;
use crate::rows::{directory_key, Edge, LoggedWrite, ReadSet, RowKey, AUTHORED};
use crate::schema::Schema;
use crate::Error;

impl Prepared {
    /// Raw work is for the operator transaction feed only.
    pub fn work(&self) -> Option<&Arc<crate::CommitWork>> {
        self.summary.as_ref()
    }
}

/// A sealed commit waiting for the fence.
pub struct Prepared {
    stop: Option<worth_exec::CancellationToken>,
    /// Keep the session and its snapshot through the publication decision.
    pub(crate) held: (Holder, Arc<super::SnapshotPin>),
    _outputs: Vec<worth_store::BlobPin>,
    /// Include authority first observed by a blind write during sealing.
    pub(crate) observations: super::Observations,
    pub(crate) branch: BranchId,
    pub(crate) seen: BranchRef,
    /// `None` when the action changed nothing.
    pub(crate) delta: Option<RootDelta>,
    /// The candidate head, valid while the branch has not moved.
    pub(crate) snapshot: Option<Snapshot>,
    pub(crate) reads: ReadSet,
    pub(crate) home_reads: ReadSet,
    /// What the action relied on of the branch catalog.
    pub(crate) catalog: super::catalog_reads::CatalogReads,
    pub(super) grant_reads: super::tx_governance::GrantReads,
    /// For a gesture adoption: the gesture and the head it adopted.
    pub(crate) adopts: Option<(BranchId, CommitId)>,
    /// What settling derived outputs did.
    pub(crate) derived: DerivedReport,
    summary: Option<Arc<crate::CommitWork>>,
    /// The stages sealing ran, in order.
    pub(crate) stages: Vec<CommitStage>,
    /// Index predicates the action ran, and the schema to re-run them under.
    pub(super) probes: (Vec<IndexProbe>, Schema),
    /// Every derived target the action settled on the head it began on.
    pub(crate) settled: BTreeSet<Target>,
}

/// How a merge or adoption advances the branch, set by the operation that
/// built the transaction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
// v2-guard: plain-data
pub struct Advancing {
    pub advance: Advance,
    pub merge_source: Option<CommitId>,
    /// For a gesture adoption: the gesture and the head it adopts, which
    /// the fence requires to be still open and unmoved.
    pub adopts: Option<(BranchId, CommitId)>,
}

/// Only the admitted replay may defer the direct-write check until publication.
#[derive(Clone, Copy)]
pub enum ReplayReview<'a> {
    CherryPick(&'a crate::GatePass<crate::CherryPickOp>),
    Revert(&'a crate::GatePass<crate::RevertCommitOp>),
}

/// Admission of the complete merge, including any cleanup discovered
/// only when the merged inputs settle. The gate reads tracked facts.
pub enum MergeSeal<'a> {
    Branch {
        source: BranchId,
        restamped: Vec<Restamp>,
        readmit: &'a mut dyn FnMut(&mut Tx, &BTreeSet<RowKey>) -> Result<(), Error>,
    },
    /// An adoption or a replay remains a direct write, with no merge gate.
    Direct {
        /// Inspection only. Home must obtain fresh direct admission at publication.
        review: Option<ReplayReview<'a>>,
        restamped: Vec<Restamp>,
        from: Option<BranchId>,
        /// A reapplication can disclose conflicts only through its admitted history.
        disclose: Option<&'a dyn Fn(&Tx, CommitId) -> Result<(), Error>>,
    },
}

impl MergeSeal<'_> {
    pub fn gate_source(&self) -> Option<BranchId> {
        match self {
            Self::Branch { source, .. } => Some(*source),
            Self::Direct { from, .. } => *from,
        }
    }
}

/// Following an identified edge can change a restamped row, and settlement
/// can retire a refreshed name. Either change requires fresh admission.
fn unchanged_keys(tx: &Tx, snapshot: &[Restamp]) -> Result<BTreeSet<RowKey>, Error> {
    let mut unchanged = BTreeSet::new();
    for (key, cell) in snapshot {
        if tx.rows.peek(key)? == *cell {
            unchanged.insert(*key);
        }
    }
    Ok(unchanged)
}

impl Prepared {
    /// Home observes this through the last cancellable publication step.
    pub fn settlement_stop(&self) -> Option<&worth_exec::CancellationToken> {
        self.stop.as_ref()
    }
}

impl Tx {
    fn take_work(&mut self, policy: ExecutionRequestPolicy) -> Result<Work, Error> {
        let stop = self.stop.clone().unwrap_or_else(uncancellable_token);
        let work = if let Some(mut work) = self.preparation.take() {
            if let Err(error) = work.narrow(self.budget, stop) {
                self.preparation = Some(work);
                return Err(error.into());
            }
            *work
        } else if let Some(team) = &self.base.workers {
            team.issue_root_work(self.budget, stop)
        } else {
            issue_root_work(policy, self.budget, stop)
        };
        work.checkpoint()?;
        Ok(self.schema.settlement_work(work))
    }

    pub(super) fn prepare_with(
        &mut self,
        policy: ExecutionRequestPolicy,
        run: impl FnOnce(&mut Tx, &Work) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let work = self.take_work(policy)?;
        let result = run(self, &work);
        self.preparation = Some(Box::new(work));
        result
    }
}

pub(crate) fn seal(
    mut tx: Tx,
    mut merge: Option<MergeSeal<'_>>,
    disclose: Option<&crate::constraints::GateDisclosure<'_>>,
    policy: ExecutionRequestPolicy,
    blobs: &BlobStore,
    now: &dyn Fn() -> Result<worth_value::Timestamp, Error>,
) -> Result<Prepared, Error> {
    if let Some(MergeSeal::Direct { review, .. }) = &merge {
        tx.governed.reviewing = match review {
            Some(ReplayReview::Revert(pass)) => tx.transition == pass.transition(),
            Some(ReplayReview::CherryPick(pass)) => tx.transition == pass.transition(),
            None => false,
        };
    }
    let work = tx.take_work(policy)?;
    let mut stages = vec![CommitStage::ApplyEdits];
    tx.check_expectations()?;
    check_effect_posture(&tx)?;
    super::settle::settle_graph(&mut tx)?;
    let track = tx.authority.write_actor().is_some() || merge.is_some();
    let gate_source = merge.as_ref().and_then(MergeSeal::gate_source);
    let restamped = match &mut merge {
        Some(MergeSeal::Branch { restamped, .. } | MergeSeal::Direct { restamped, .. }) => {
            std::mem::take(restamped)
        }
        None => Vec::new(),
    };
    let mut maintenance = unchanged_keys(&tx, &restamped)?;
    maintenance.extend(tx.refresh_scopes(&tx.rows.changes()?, track)?);
    let mut refreshed = Vec::with_capacity(maintenance.len());
    for key in maintenance {
        refreshed.push((key, tx.rows.peek(&key)?));
    }
    stages.push(CommitStage::UpdateIndirectIndexKeysAndDerivedViews);
    let settled = settle_derived(&mut tx, &work)?;
    work.checkpoint()?;
    stages.push(CommitStage::RunConstraintsAndInvariants);
    let edited = tx.rows.changes()?;
    tx.check(&work)?;
    work.checkpoint()?;
    settle_postures(&tx.postures, &mut tx.rows)?;
    let unchanged = unchanged_keys(&tx, &refreshed)?;
    let authorized = authorize(&mut tx, &unchanged)?;
    stages.push(CommitStage::SettleRemainingRequiredOutputs);
    let (settled, checked) = authorized.settle_remaining((&edited, &restamped), settled, &work)?;
    drop(edited);
    work.checkpoint()?;
    // Reapplying a merge is a direct write with a real second parent.
    // The final settlement decides whether either kind of merge can land.
    tx.disputes = match &settled {
        Some(settlement) => settlement.disputes(&tx, &work)?,
        None => Default::default(),
    };
    // Pairs with no valid direction always refuse. Count outstanding
    // branch and endpoint choices only after readmission checks disclosure.
    if !tx.blocked_disputes().is_empty() {
        return Err(Error::ReleaseUnavailable);
    }
    let merge_from = match merge {
        Some(MergeSeal::Branch {
            source, readmit, ..
        }) => {
            let unchanged = unchanged_keys(&tx, &refreshed)?;
            readmit(&mut tx, &unchanged)?;
            Some(source)
        }
        Some(MergeSeal::Direct { disclose, .. }) => {
            if tx.has_disputes()
                && let Some(from) = tx.advancing.merge_source
                && tx.authority.disclosure_audience().is_some()
            {
                disclose.ok_or(Error::ReleaseUnavailable)?(&tx, from)?;
            }
            None
        }
        None if tx.has_disputes() && tx.authority.disclosure_audience().is_some() => {
            return Err(Error::ReleaseUnavailable);
        }
        None => None,
    };
    if let Some((_, fault)) = tx.unreadable_disputes().first() {
        return Err(Error::Store((**fault).clone()));
    }
    if !tx.derived_conflicts().is_empty() {
        return Err(Error::MergeConflicts {
            conflicts: tx.derived_conflicts().len(),
        });
    }
    let (writes, mut home) = checked.into_writes();
    if !tx.reference.is_live()
        && home
            .iter()
            .any(|w| !super::tx_home::local_commit_write(w, &tx.reference))
    {
        return Err(Error::EffectPosture { branch: tx.branch });
    }
    tx.check_frozen(&writes)?;
    tx.retain_references(blobs, &writes, &home)?;
    let gesture = tx.gesture_evidence(settled.as_ref())?;
    let mut settled = settled;
    let summary = settled
        .as_mut()
        .map_or_else(
            || tx.schema.observing_work().then(Box::default),
            |s| s.attempt.work.take(),
        )
        .map(|mut summary| {
            summary.global_scans += tx.rows.reads().table_scans;
            summary.rows_read += tx.rows.reads().scanned_rows;
            summary.writes(&tx, &writes);
            Arc::from(summary)
        });
    let (state, report, settled, materialized) = match settled {
        Some(result) => {
            result.attempt.keep();
            (
                Some(result.state),
                result.report,
                result.targets,
                Some(result.materialized),
            )
        }
        None => (None, DerivedReport::default(), BTreeSet::new(), None),
    };
    let effects = std::mem::take(&mut tx.effects);
    // A preview intent keeps its branch even without domain writes.
    let governed = (!tx.reference.is_live() && !effects.is_empty())
        || !writes.is_empty()
        || tx.reconciles
        || !tx.governed.approvers.is_empty()
        || !tx.governed.bypassed.is_empty()
        || tx.advancing.merge_source.is_some()
        || tx.advancing.advance == Advance::GestureAdopt;
    // Sealing checked every edited row against the program's rules; a
    // branch whose other rows were known to keep them still does, while a
    // pending write under another rule set invalidates inherited evidence.
    let target = tx.schema.invariant_digest();
    let reconciled = match tx.reconciles || tx.reference.reconciled.covers(target) {
        true => target,
        false => crate::schema::InvariantSetDigest::UNRECONCILED,
    };
    // Break glass must be able to record its audit while a gate refuses.
    let mut snapshot = if governed || tx.audits {
        let mut snapshot = tx.candidate(materialized)?;
        for check in &tx.answer_checks {
            check(&tx, &snapshot, &work)?;
        }
        snapshot.derived = state;
        snapshot.gesture = gesture;
        if governed {
            tx.check_policy(&snapshot, &work, disclose, gate_source, now)?;
        }
        Some(snapshot)
    } else {
        None
    };
    let delta = if let Some(candidate) = &mut snapshot {
        let previous = tx
            .base
            .derived
            .entry(tx.branch)
            .filter(|entry| entry.head() == tx.reference.head);
        let derived = crate::derived::DerivedDelta::capture(
            candidate.derived.as_mut(),
            previous,
            &tx.schema,
            (tx.rows.base(), &candidate.rows),
            &writes,
            tx.commit_clock()?,
        )?;
        // Staging applies the replacements incrementally onto the paged head;
        // release the working settlement graph unless no prior head existed on
        // a non-genesis branch and staging must persist a full rebuild.
        if previous.is_some() || tx.reference.clock == 0 {
            candidate.release_derived();
        }
        tx.created.record(&mut home);
        let commit = CommitRecord {
            derived,
            branch: tx.branch,
            kind: tx.kind,
            advance: tx.advancing.advance,
            source: if tx.kind == crate::git::CommitKind::CherryPick {
                tx.governed.replayed_from
            } else {
                tx.advancing.merge_source
            },
            undo_group: tx.undo_group,
            meta: tx.account(&candidate.rows, &writes)?,
            writes,
            home,
            effects,
            reconciled,
        };
        if merge_from.is_some() || (!tx.reference.is_live() && commit.advance == Advance::Merge) {
            // Only the admitting branch can authorize export of protected
            // values. A preview may point at the very same commit as MAIN.
            let changes = super::apply::changes_of(tx.rows.base(), &commit.writes)?;
            super::stages::check_transfer(&tx.base, &commit, merge_from, &changes)?;
        }
        Some(RootDelta::transaction(
            vec![super::RefOp::PublishCommit(commit.into())],
            Vec::new(),
        ))
    } else if !home.is_empty() || !effects.is_empty() {
        Some(RootDelta::Transaction {
            ops: Vec::new(),
            writes: home,
            effects,
        })
    } else {
        None
    };
    // A settled record no row materializes still stores its own cells.
    if let Some(commit) = delta.as_ref().and_then(RootDelta::commit) {
        for cell in commit.derived.settled_cells() {
            tx.blobs.hold(blobs, cell)?;
        }
    }
    work.checkpoint()?;
    if let Some(stop) = work.exceeded() {
        return Err(stop.into());
    }
    Ok(Prepared {
        stop: tx.stop,
        held: tx.held,
        observations: tx.observations,
        _outputs: tx.blobs.outputs,
        branch: tx.branch,
        seen: tx.reference,
        delta,
        snapshot,
        reads: tx.rows.into_reads(),
        home_reads: tx.home.into_reads(),
        catalog: tx.catalog,
        grant_reads: tx.grant_reads,
        adopts: tx.advancing.adopts,
        derived: report,
        summary,
        stages,
        probes: (tx.probes.take(), tx.schema.clone()),
        settled,
    })
}

/// Stores `bytes` and answers the reference a row holds for them.
pub(super) fn store_blob(
    blobs: &BlobStore,
    bytes: &[u8],
    pins: &mut Vec<worth_store::BlobPin>,
) -> Result<BlobRef, Error> {
    let mut writer = blobs.writer()?;
    writer.push(bytes)?;
    let pin = writer.commit_pinned()?;
    let id = pin.id();
    pins.push(pin);
    let content = id.to_bytes();
    Ok(BlobRef::new(
        content,
        id.to_bytes(),
        usize_to_u64(bytes.len()),
    ))
}

impl crate::CommitWork {
    fn writes(&mut self, tx: &Tx, writes: &[LoggedWrite]) {
        let schema = &tx.schema;
        let (mut authored, mut derived) = (BTreeSet::new(), BTreeSet::new());
        for write in writes.iter().filter(|w| !w.restamped) {
            let key = write.key;
            let id = key.entity();
            if key.bundled() || key == directory_key(id) {
                if schema.emitted(id.table()) || (key.bundled() && schema.produces(key.aspect())) {
                    derived.insert(id);
                } else if write.phase == AUTHORED {
                    authored.insert(id);
                }
            } else if let Some(edge) = Edge::from_out_row(&key)
                && write.phase == AUTHORED
                && tx.edges.get(&key) == Some(&super::tx_graph::EdgeOrigin::Authored)
                && !schema
                    .classes()
                    .child(id.table())
                    .is_some_and(|c| c.via == edge.kind)
                && let Ok(link) = schema.relation(edge.kind)
                && link.linked_field().is_none()
                && (!link.symmetric() || edge.from <= edge.to)
            {
                self.authored_writes += 1;
            }
        }
        self.authored_writes += usize_to_u64(authored.len());
        self.derived_rows_changed = usize_to_u64(derived.len());
    }
}
