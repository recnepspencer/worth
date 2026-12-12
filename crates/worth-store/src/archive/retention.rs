//! Retire a closed base only after its successor has been witnessed.
//! Every part belongs to one immutable inventory namespace. Deduplication
//! is within that namespace, so no other base can reference these paths.
use super::{hex, range, AnchorRequest, BackupArchive, RecoveryLimits};
use crate::{ArchiveState, ArchiveStatus, BackupId, Error, RangeReceipt, Store};

// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PruneReport {
    pub base: BackupId,
    pub from: u64,
    pub through: u64,
    pub files: usize,
    pub pinned: bool,
    pub audit_hold: bool,
}

impl Store {
    /// The owner attests independent verification and custody of the anchor
    /// ID, just as activation attests custody of a completed backup ID.
    pub fn confirm_witness(
        &self,
        request: &AnchorRequest,
        retained: [u8; 32],
    ) -> Result<ArchiveStatus, Error> {
        let mut m = self.manifest.lock()?;
        let mut a = m
            .archive
            .filter(|a| a.state == ArchiveState::Active)
            .ok_or(Error::ArchiveState)?;
        let ack = a.ack.ok_or(Error::ArchiveState)?;
        // A rollover may finish signing after the exporter has advanced.
        // Both commitments are still independently bound by the current receipt.
        if request.id() != retained
            || !(request.covers(ack.base.digest, ack.through, ack.prefix)
                || request.covers(ack.base.digest, a.cut, ack.base_prefix))
        {
            return Err(Error::ArchiveDiverged);
        }
        if a.witness.is_none_or(|lsn| lsn < request.end_lsn()) {
            a.witness = Some(request.end_lsn());
            self.publish_archive(&mut m, a)?;
        }
        drop(m);
        self.archive_status()?.ok_or(Error::ArchiveState)
    }
}

fn pin(base: BackupId) -> String {
    format!("{}-pin", hex(&base.attempt))
}

impl BackupArchive {
    /// A pin protects the entire chain under this immutable base.
    pub fn pin_base(&mut self, base: BackupId, retain: bool) -> Result<(), Error> {
        if self.discover(base.attempt)? != Some(base) {
            return Err(Error::ArchiveDiverged);
        }
        let path = pin(base);
        if retain {
            self.publish_descriptor(&path, &base.to_bytes())
        } else {
            if self.read(&path, 64)? != base.to_bytes() {
                return Err(Error::ArchiveDiverged);
            }
            self.media.remove(&path)?;
            self.media.sync_namespace("")
        }
    }

    pub fn prune(
        &mut self,
        store: &Store,
        old: RangeReceipt,
        limits: RecoveryLimits,
        apply: Option<PruneReport>,
    ) -> Result<PruneReport, Error> {
        let a = store
            .manifest
            .lock()?
            .archive
            .filter(|a| a.state == ArchiveState::Active)
            .ok_or(Error::ArchiveState)?;
        let current = a.ack.ok_or(Error::ArchiveState)?;
        if current.base == old.base
            || current.archive != old.archive
            || current.base_prefix != old.prefix
            || old.through != a.cut
        {
            return Err(Error::ArchiveDiverged);
        }
        self.verify_chain(current, limits)?;
        let chain = self.verify_chain(old, limits)?;
        let base = chain.base().receipt();
        if base.cut.home != store.home()
            || base.cut.lineage != a.lineage
            || base.cut.release != a.release
            || self.successor(base, old)?.is_some()
        {
            return Err(Error::ArchiveDiverged);
        }
        let mut descriptors = vec![format!("{}-base", hex(&old.base.attempt))];
        let mut namespaces = std::collections::BTreeSet::from([hex(&old.base.attempt)]);
        for index in 0..chain.ranges().len() {
            let (prev, interval) = chain.interval(index)?;
            descriptors.push(range::path(range::key(prev)));
            namespaces.insert(format!(
                "r-{}",
                hex(&range::namespace(prev, interval.through))
            ));
        }
        let parts: Vec<_> = self
            .media
            .list("")?
            .into_iter()
            .filter(|path| {
                let raw = path.strip_prefix("r-").unwrap_or(path);
                let Some((_, suffix)) = raw.split_once('-') else {
                    return false;
                };
                let Some(ns) = path.strip_suffix(suffix).and_then(|s| s.strip_suffix('-')) else {
                    return false;
                };
                namespaces.contains(ns)
                    && (matches!(suffix, "frames" | "inventory" | "chunks")
                        || suffix.split_once('-').is_some_and(|(k, d)| {
                            matches!(k, "1" | "2")
                                && d.len() == 64
                                && d.bytes().all(|b| b.is_ascii_hexdigit())
                        }))
            })
            .collect();
        let report = PruneReport {
            base: old.base,
            from: base.cut.through,
            through: old.through,
            files: parts.len() + descriptors.len(),
            pinned: self.media.stat(&pin(old.base))?.is_some(),
            audit_hold: a.witness.is_none_or(|n| n < a.cut),
        };
        if let Some(expected) = apply {
            if expected != report
                || report.pinned
                || report.audit_hold
                || store.manifest.lock()?.archive != Some(a)
            {
                return Err(Error::ArchiveState);
            }
            for name in descriptors {
                self.media.remove(&name)?;
            }
            self.media.sync_namespace("")?;
            for name in parts {
                self.media.remove(&name)?;
            }
            self.media.sync_namespace("")?;
        }
        Ok(report)
    }
}
