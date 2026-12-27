use super::{
    backup, blob_gc::Reachability, declarations::Declarations, later_revocations::LaterRevocations,
    open::replay_prefix, Home,
};
use worth_id::{usize_to_u64, CommitId, HomeId};
use worth_relational::{DbRoot, MAIN};
use worth_relational::{EffectState, Error, Schema};
use worth_relational::{RowChange, RowKey, Scope, SystemCluster};
use worth_store::{
    ArchiveEnd, ArchiveId, ArchiveStatus, BackupArchive, BlobCharges, RecoveryLimits,
    RecoveryPoint, VerifiedChain,
};

impl Home {
    pub(super) fn cover_held_tail(&self) -> Result<u64, Error> {
        let shown = self.shown_end()?;
        self.store()
            .cover_archive_tail(shown)
            .map_err(|e| self.poisoned_by(e.into()))?;
        Ok(shown)
    }

    pub fn archive_step(
        &self,
        dst: &mut BackupArchive,
        limit: u64,
    ) -> Result<ArchiveStatus, Error> {
        let covered = self.shown_range(self.cover_held_tail()?)?;
        let root = self.writer()?.root.clone();
        let status = dst.archive_step(&covered, limit, |records| {
            let mut refs = BlobCharges::new();
            for record in records {
                let logged = Reachability::logged(record.payload())?;
                refs.extend(Reachability::suffix(&root, &logged.delta)?);
            }
            Ok::<_, Error>(refs)
        })?;
        self.log_covered();
        Ok(status)
    }

    pub fn end_archive(
        &self,
        expected: ArchiveId,
        mode: ArchiveEnd,
    ) -> Result<ArchiveStatus, Error> {
        let _checkpoint = self.checkpoint_guard()?;
        let _writer = self.writer()?;
        Ok(self.store().end_archive(expected, mode)?)
    }
}

pub fn authority_marks(chain: &VerifiedChain) -> Result<Vec<i64>, Error> {
    let mut high = chain.base().receipt().cut.authority_floor;
    let mut marks = vec![high];
    for record in chain.records() {
        high = high.max(Reachability::logged(record.payload())?.clock);
        marks.push(high);
    }
    Ok(marks)
}

// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct RetainedEffects {
    pub pending: u64,
    pub in_flight: u64,
    pub accepted: u64,
    pub completed: u64,
    pub uncertain: u64,
    pub failed: u64,
    pub cancelled: u64,
}

// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PrefixReport {
    pub point: RecoveryPoint,
    pub applied: u64,
    pub authority_floor: i64,
    pub main_head: CommitId,
    pub branches: usize,
    pub commits: usize,
    pub tags: u64,
    pub blobs: usize,
    pub excluded_uploads: u64,
    pub excluded_finished: u64,
    pub attached_tickets: u64,
    pub keyed_receipts: u64,
    pub keyed_watermark: Option<worth_value::Timestamp>,
    pub home_grants: u64,
    pub effects: RetainedEffects,
    pub unknown_later_provider_history: bool,
    /// Access the archive withdraws after `point`, which a restore there
    /// would bring back.
    pub later_revocations: LaterRevocations,
}

fn home_facts(root: &DbRoot, report: &mut PrefixReport) -> Result<(), Error> {
    for cluster in [
        SystemCluster::Effects,
        SystemCluster::KeyedRuns,
        SystemCluster::HomeGrants,
    ] {
        // Held preview markers share the cluster with their ledger records.
        let range = if cluster == SystemCluster::Effects {
            worth_relational::ledger_range()
        } else {
            RowKey::cluster_range(Scope::Home, cluster.id())
        };
        let mut valid = Ok(());
        root.home_rows.scan(&range, |key, row| {
            if cluster == SystemCluster::KeyedRuns {
                if key.aspect().get() == 0 {
                    report.keyed_receipts += 1;
                } else {
                    match worth_relational::retention_watermark(row.cell()) {
                        Ok(mark) => report.keyed_watermark = Some(mark),
                        Err(error) => valid = Err(error),
                    }
                }
            } else if cluster == SystemCluster::HomeGrants {
                report.home_grants += 1;
            } else {
                let effects = &mut report.effects;
                match worth_relational::decode_effect(row.cell()) {
                    Err(error) => valid = Err(error),
                    Ok(record) => match record.state() {
                        EffectState::Pending => effects.pending += 1,
                        EffectState::InFlight { .. } => effects.in_flight += 1,
                        EffectState::Accepted => effects.accepted += 1,
                        EffectState::Completed => effects.completed += 1,
                        EffectState::Uncertain => effects.uncertain += 1,
                        EffectState::Failed => effects.failed += 1,
                        EffectState::Cancelled => effects.cancelled += 1,
                    },
                }
            }
        })?;
        valid?;
    }
    for branch in root.home_rows.grant_branches() {
        root.home_rows
            .branch_grants(branch, None, |_, _| report.home_grants += 1)?;
    }
    Ok(())
}

pub fn inspect_prefix(
    chain: &VerifiedChain,
    point: RecoveryPoint,
    home: HomeId,
    identity: ([u8; 32], [u8; 32]),
    schema: &Schema,
    limits: RecoveryLimits,
) -> Result<PrefixReport, Error> {
    reconstruct(chain, point, home, identity, schema, limits).map(|(_, report, _)| report)
}

/// The state at `point`, what it holds, and the rows that would withdraw
/// from it the access the rest of `chain` revokes.
pub(super) fn reconstruct(
    chain: &VerifiedChain,
    point: RecoveryPoint,
    home: HomeId,
    identity: ([u8; 32], [u8; 32]),
    schema: &Schema,
    limits: RecoveryLimits,
) -> Result<(DbRoot, PrefixReport, Vec<RowChange>), Error> {
    chain.admit(limits)?;
    let selected = chain.selected(point)?;
    let (base, report) = backup::load_base(
        chain.base(),
        home,
        identity.0,
        identity.1,
        schema,
        (limits, Some(chain.blobs().read_view())),
    )?;
    let cut = report.cut;
    let replay = replay_prefix(
        (base, cut.authority_floor),
        selected,
        schema,
        &Declarations::installed(schema)?,
        true,
        Some(cut.through),
    )?;
    let mut charges = replay.charges.into_iter();
    for (records, inventory) in chain.ranges() {
        let mut expected = BlobCharges::new();
        for record in records.iter().take_while(|r| r.lsn().get() <= point.lsn()) {
            let (lsn, refs) = charges
                .next()
                .ok_or(Error::Corrupt("missing archive frame"))?;
            if record.lsn().get() != lsn {
                return Err(Error::Corrupt("archive frame position"));
            }
            expected.extend(refs);
        }
        let complete = records.last().is_some_and(|r| r.lsn().get() <= point.lsn());
        if (complete && expected != *inventory)
            || expected
                .iter()
                .any(|(id, len)| inventory.get(id) != Some(len))
        {
            return Err(Error::Corrupt("archive blob closure"));
        }
    }
    let root = replay.root;
    let reach = Reachability::backup(&root)?;
    let blobs = reach
        .retained
        .as_ref()
        .ok_or(Error::Corrupt("missing selection inventory"))?;
    if !selected.is_empty() {
        backup::check_structure(&root, schema, &reach, blobs)?;
    }
    for (&id, &length) in blobs {
        if chain.blobs().reader(id)?.len() != length {
            return Err(Error::Corrupt("selected blob length"));
        }
    }
    let (later_revocations, withdrawals) =
        LaterRevocations::after(&root, chain, point, schema.policy())?;
    let mut result = PrefixReport {
        point,
        applied: usize_to_u64(selected.len()),
        authority_floor: replay.clock,
        main_head: root.reference(MAIN)?.head,
        branches: root.branches.keys().count(),
        commits: root.graph.by_id.len(),
        tags: reach.tags,
        blobs: blobs.len(),
        excluded_uploads: reach.uploading,
        excluded_finished: reach.finished,
        attached_tickets: reach.attached,
        keyed_receipts: 0,
        keyed_watermark: None,
        home_grants: 0,
        effects: RetainedEffects::default(),
        unknown_later_provider_history: true,
        later_revocations,
    };
    home_facts(&root, &mut result)?;
    Ok((root, result, withdrawals))
}
