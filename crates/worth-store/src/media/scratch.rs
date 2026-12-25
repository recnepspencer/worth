//! `ScratchMedia`: a private namespace on an already open store's media for
//! bytes that never outlive the call that writes them: the scratch archive
//! and object store a replica transfer packs or unpacks through.
//!
//! Every name maps to one flat artifact `{dir}/s{n}-{escaped name}` (`_`
//! becomes `_u`, `/` becomes `_s`), so the owner of `dir` drops every
//! scratch namespace by removing the leaves of `dir`, and a reopen sweeps
//! what a crash left. Scratch bytes are never trusted after a crash, so a
//! sync is moot: [`Media::sync`] and [`Media::sync_namespace`] return
//! without touching the device. Durable operations (replace, truncate,
//! remove) still reach it, through the owning store's fused handle.
//!
//! The scratch namespace is not a device of its own: the store that owns
//! the inner handle already holds its writer lock. [`Media::lock`] leases
//! this namespace alone, so one scratch handle has one writer, unlike the
//! seam's other wrappers, which return the underlying device's lease.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use super::seam::WriterLease;
use crate::{AchievedDurability, Error, Media, MediaCounterObserver, SyncStrength};

/// Where a replica source packs an export: an open store sweeps it, since
/// no export outlives the open that wrote it.
pub(crate) const EXPORT_DIR: &str = "replica-export";

/// Distinguishes the scratch namespaces of one process.
static NEXT: AtomicU64 = AtomicU64::new(0);

pub(crate) struct ScratchMedia {
    inner: Arc<dyn Media>,
    dir: &'static str,
    /// `s{n}-`: the leaf prefix of every artifact of this namespace.
    prefix: String,
    writer: Arc<AtomicBool>,
}

impl ScratchMedia {
    /// A fresh, empty namespace under `dir` of `inner`.
    pub(crate) fn fresh(inner: Arc<dyn Media>, dir: &'static str) -> Arc<dyn Media> {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        Arc::new(Self {
            inner,
            dir,
            prefix: format!("s{n}-"),
            writer: Arc::default(),
        })
    }

    fn path(&self, name: &str) -> String {
        format!("{}/{}{}", self.dir, self.prefix, escape(name))
    }

    /// The leaves of `dir` this namespace owns, unescaped.
    fn own(&self) -> Result<Vec<String>, Error> {
        Ok(self
            .inner
            .list(self.dir)?
            .into_iter()
            .filter_map(|leaf| leaf.strip_prefix(&self.prefix).and_then(unescape))
            .collect())
    }
}

impl Drop for ScratchMedia {
    /// Best effort: whatever a failure leaves, the owner's next sweep drops.
    fn drop(&mut self) {
        if let Ok(names) = self.own() {
            for name in names {
                drop(self.inner.remove(&self.path(&name)));
            }
        }
    }
}

fn escape(name: &str) -> String {
    let mut out = String::with_capacity(name.len().saturating_add(8));
    for c in name.chars() {
        match c {
            '_' => out.push_str("_u"),
            '/' => out.push_str("_s"),
            c => out.push(c),
        }
    }
    out
}

fn unescape(leaf: &str) -> Option<String> {
    let mut out = String::with_capacity(leaf.len());
    let mut chars = leaf.chars();
    while let Some(c) = chars.next() {
        out.push(match c {
            '_' => match chars.next()? {
                'u' => '_',
                's' => '/',
                _ => return None,
            },
            c => c,
        });
    }
    Some(out)
}

impl Media for ScratchMedia {
    fn lock(&self) -> Result<WriterLease, Error> {
        WriterLease::acquire(&self.writer)
    }

    fn exclude_readers(&self, name: &str) -> Result<Option<crate::ReaderExclusion>, Error> {
        self.inner.exclude_readers(&self.path(name))
    }

    fn read_range(&self, name: &str, offset: u64, len: usize) -> Result<Vec<u8>, Error> {
        self.inner.read_range(&self.path(name), offset, len)
    }

    fn write_at(&self, name: &str, offset: u64, bytes: &[u8]) -> Result<(), Error> {
        self.inner.write_at(&self.path(name), offset, bytes)
    }

    fn append(&self, name: &str, bytes: &[u8]) -> Result<u64, Error> {
        self.inner.append(&self.path(name), bytes)
    }

    fn sync(&self, _: &str, _: SyncStrength) -> Result<AchievedDurability, Error> {
        Ok(AchievedDurability::PowerLoss)
    }

    fn sync_namespace(&self, _: &str) -> Result<(), Error> {
        Ok(())
    }

    fn atomic_replace(&self, name: &str, bytes: &[u8]) -> Result<(), Error> {
        self.inner.atomic_replace(&self.path(name), bytes)
    }

    fn truncate(&self, name: &str, len: u64) -> Result<(), Error> {
        self.inner.truncate(&self.path(name), len)
    }

    fn remove(&self, name: &str) -> Result<(), Error> {
        self.inner.remove(&self.path(name))
    }

    fn list(&self, dir: &str) -> Result<Vec<String>, Error> {
        let within = if dir.is_empty() {
            String::new()
        } else {
            format!("{dir}/")
        };
        let mut names = BTreeSet::new();
        for name in self.own()? {
            if let Some(rest) = name.strip_prefix(&within) {
                names.insert(rest.split('/').next().unwrap_or(rest).to_owned());
            }
        }
        Ok(names.into_iter().collect())
    }

    fn stat(&self, name: &str) -> Result<Option<u64>, Error> {
        self.inner.stat(&self.path(name))
    }

    fn observer(&self) -> MediaCounterObserver {
        self.inner.observer()
    }
}

/// Removes every leaf of `dir`: what scratch namespaces and spilled
/// streams an interrupted open left behind.
pub(crate) fn sweep(media: &dyn Media, dir: &str) -> Result<(), Error> {
    for leaf in media.list(dir)? {
        media.remove(&format!("{dir}/{leaf}"))?;
    }
    Ok(())
}
