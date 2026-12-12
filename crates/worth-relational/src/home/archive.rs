use super::{backup, blob_gc::Reachability, declarations::Declarations, open::replay_prefix, Home};
use crate::commit::{DbRoot, MAIN};
use crate::rows::{RowKey, Scope, SystemCluster};
use crate::{EffectState, Error, Schema};
use worth_id::{usize_to_u64, CommitId, HomeId};
use worth_store::{
    ArchiveEnd, ArchiveId, ArchiveStatus, BackupArchive, BlobCharges, RecoveryLimits,
    RecoveryPoint, VerifiedChain,
};

impl Home {
    pub fn archive_checkpoint(&self, dst: &mut BackupArchive) -> Result<u64, Error> {
        crate::lifecycle::admit::<crate::lifecycle::CheckpointOp>(&self.shared.admission)?;
        self.checkpoint_at(Some(dst))
    }

    // Called under checkpoint serialization. Only the append door is shut
    // during destination I/O. Completion of already appended groups uses
    // the writer directly. Hand the fence back to that writer at capture.
    pub(super) fn capture_writer(
        &self,
        dst: Option<&mut BackupArchive>,
        limits: Option<RecoveryLimits>,
    ) -> Result<std::sync::MutexGuard<'_, super::Writer>, Error> {
        let Some(dst) = dst else { return self.writer() };
        let gate = self
            .shared
            .append_gate
            .lock()
            .map_err(|_| Error::Poisoned)?;
        drop(self.await_all_shown()?);
        let tip = self.store().last_lsn().get();
        let mut status = self
            .store()
            .archive_status()?
            .ok_or(worth_store::Error::ArchiveState)?;
        while status.acknowledged.is_none_or(|ack| ack.through() < tip) {
            status = self.export_range(dst, u64::MAX, limits)?;
        }
        self.store().seal_archive_cut(tip)?;
        let writer = self.writer()?;
        drop(gate);
        Ok(writer)
    }

    pub fn archive_step(
        &self,
        dst: &mut BackupArchive,
        limit: u64,
    ) -> Result<ArchiveStatus, Error> {
        self.export_range(dst, limit, None)
    }

    fn export_range(
        &self,
        dst: &mut BackupArchive,
        limit: u64,
        limits: Option<RecoveryLimits>,
    ) -> Result<ArchiveStatus, Error> {
        let mut snapshot = None;
        dst.archive_step(self.store(), limit, limits, |record| {
            // Take one snapshot after the WAL loan fixes the end of the range.
            let root = match &snapshot {
                Some(root) => root,
                None => snapshot.insert(self.writer()?.root.clone()),
            };
            let logged = Reachability::logged(record.payload())?;
            Reachability::suffix(root, &logged.delta)
        })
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

pub fn authority_marks(chain: &VerifiedChain) -> impl Iterator<Item = Result<i64, Error>> + '_ {
    let mut high = chain.base().receipt().cut.authority_floor;
    std::iter::once(Ok(high)).chain(chain.records().map(move |record| {
        high = high.max(Reachability::logged(record?.payload())?.clock);
        Ok(high)
    }))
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
}

fn home_facts(root: &DbRoot, report: &mut PrefixReport) -> Result<(), Error> {
    for cluster in [
        SystemCluster::Effects,
        SystemCluster::KeyedRuns,
        SystemCluster::HomeGrants,
    ] {
        // Held preview markers share the cluster with their ledger records.
        let range = if cluster == SystemCluster::Effects {
            crate::effects::ledger_range()
        } else {
            RowKey::cluster_range(Scope::Home, cluster.id())
        };
        let mut valid = Ok(());
        root.home_rows.scan(&range, |key, row| {
            if cluster == SystemCluster::KeyedRuns {
                if key.aspect().get() == 0 {
                    report.keyed_receipts += 1;
                } else {
                    match crate::rows::RetentionRow::decode(row.cell()) {
                        Ok(mark) => report.keyed_watermark = Some(mark.watermark),
                        Err(error) => valid = Err(error),
                    }
                }
            } else if cluster == SystemCluster::HomeGrants {
                report.home_grants += 1;
            } else {
                let effects = &mut report.effects;
                match crate::effects::record::EffectRecord::decode(row.cell()) {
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
    reconstruct(chain, point, home, identity, schema, limits).map(|(_, report)| report)
}

pub(super) fn reconstruct(
    chain: &VerifiedChain,
    point: RecoveryPoint,
    home: HomeId,
    identity: ([u8; 32], [u8; 32]),
    schema: &Schema,
    limits: RecoveryLimits,
) -> Result<(DbRoot, PrefixReport), Error> {
    chain.admit(limits)?;
    let selected = chain.selected(point)?;
    let (base, report) = backup::load_base(
        chain.base(),
        home,
        identity.0,
        identity.1,
        schema,
        (limits, Some(chain.blobs().clone())),
    )?;
    let cut = report.cut;
    let applied = usize_to_u64(selected.len());
    let (root, clock) = replay(chain, point, (base, cut.authority_floor), schema, selected)?;
    let reach = Reachability::backup(&root)?;
    let blobs = reach
        .retained
        .as_ref()
        .ok_or(Error::Corrupt("missing selection inventory"))?;
    if applied != 0 {
        backup::check_structure(&root, schema, &reach, blobs)?;
    }
    for (&id, &length) in blobs {
        if chain.blobs().reader(id)?.len() != length {
            return Err(Error::Corrupt("selected blob length"));
        }
    }
    let mut result = PrefixReport {
        point,
        applied,
        authority_floor: clock,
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
    };
    home_facts(&root, &mut result)?;
    Ok((root, result))
}

// Spill resident trees through the normal checkpoint codec. Scratch owns
// these pages. No Store manifest or child is published between batches.
fn replay(
    chain: &VerifiedChain,
    point: RecoveryPoint,
    mut state: (DbRoot, i64),
    schema: &Schema,
    mut selected: impl ExactSizeIterator<
        Item = Result<worth_store::RecoveredRecord, worth_store::Error>,
    >,
) -> Result<(DbRoot, i64), Error> {
    let declarations = Declarations::installed(schema)?;
    let mut ranges = chain.ranges();
    let mut covered = chain.base().blobs().clone();
    let mut expected = BlobCharges::new();
    let mut current = None;
    let mut charge = |lsn, refs: BlobCharges| {
        if current.is_none() {
            current = Some(
                ranges
                    .next()
                    .ok_or(Error::Corrupt("missing archive range"))??,
            );
        }
        let (through, inventory) = current
            .as_ref()
            .ok_or(Error::Corrupt("missing archive range"))?;
        expected.extend(refs);
        if lsn == *through || lsn == point.lsn() {
            // Only the first range needing a blob carries its bytes.
            expected.retain(|id, len| covered.get(id) != Some(len));
            if (lsn == *through && expected != *inventory)
                || expected
                    .iter()
                    .any(|(id, len)| inventory.get(id) != Some(len))
            {
                return Err(Error::Corrupt("archive blob closure"));
            }
            covered.extend(inventory);
            current = None;
            expected.clear();
        }
        Ok(())
    };
    while selected.len() != 0 {
        let mut remaining = 4usize << 20;
        let batch = std::iter::from_fn(|| {
            if remaining == 0 {
                return None;
            }
            let item = selected.next()?;
            if let Ok(record) = &item {
                remaining = remaining.saturating_sub(record.payload().len());
            }
            Some(item)
        })
        .take(32);
        let replay = replay_prefix(
            state,
            batch,
            schema,
            declarations,
            true,
            Some(chain.base().receipt().cut.through),
            &mut charge,
        )?;
        state = (replay.root, replay.clock);
        if selected.len() != 0 {
            let (body, links) = super::checkpoint::flush(&state.0, state.1, declarations, None)?;
            let top = crate::pages::write_body(state.0.pages.writer()?, &body, &links)?;
            state.0 = super::checkpoint::reopen(&state.0, top, declarations)?.0;
        }
    }
    Ok(state)
}
