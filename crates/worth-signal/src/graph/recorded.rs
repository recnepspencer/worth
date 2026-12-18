//! A fork shares an ordered dependency list. A fanout typically changes
//! one stamp across several reads. Keep that observation inline against the
//! shared list, never chaining patches or moving reverse-index entries.

use std::borrow::Cow;
use std::num::NonZeroU32;
use std::sync::Arc;

use worth_id::{CommitSeq, RecoveryEpoch, Stamp};

use super::dependency::Dep;

#[derive(Clone, Copy)]
struct Observation {
    positions: NonZeroU32,
    epoch: RecoveryEpoch,
    seq: CommitSeq,
}

impl Observation {
    // Short lists can share one commit stamp across many reads. Long
    // lists retain the full ordinal without growing every graph slot.
    fn covers(self, at: usize, len: usize) -> bool {
        if len <= 32 {
            self.positions.get() & (1 << at) != 0
        } else {
            usize::try_from(self.positions.get()).ok() == Some(at + 1)
        }
    }

    fn record(previous: Option<Self>, at: usize, len: usize, stamp: Stamp) -> Option<Self> {
        let positions = match previous {
            Some(old) if len <= 32 && old.epoch == stamp.epoch() && old.seq == stamp.seq() => {
                old.positions.get() | (1 << at)
            }
            Some(_) => return None,
            None if len <= 32 => 1 << at,
            None => u32::try_from(at + 1).ok()?,
        };
        Some(Self {
            positions: NonZeroU32::new(positions)?,
            epoch: stamp.epoch(),
            seq: stamp.seq(),
        })
    }
}

#[derive(Clone)]
pub(crate) struct Recorded<K> {
    pub(super) targets: Arc<Vec<Dep<K>>>,
    changed: Option<Observation>,
}

impl<K> From<Vec<Dep<K>>> for Recorded<K> {
    fn from(deps: Vec<Dep<K>>) -> Self {
        Self {
            targets: Arc::new(deps),
            changed: None,
        }
    }
}

impl<K: Clone> Recorded<K> {
    /// Observe the actual stamps for verification, diagnostics and export.
    /// Topology-only callers may inspect the targets directly.
    pub(super) fn observed(&self) -> impl Iterator<Item = Cow<'_, Dep<K>>> + '_ {
        self.targets.iter().enumerate().map(|(at, dep)| {
            let mut dep = Cow::Borrowed(dep);
            if let Some(change) = self.changed.filter(|c| c.covers(at, self.targets.len())) {
                let stamp = Stamp::new(change.epoch, change.seq);
                match dep.to_mut() {
                    Dep::Row { seen, .. } => *seen = Some(stamp),
                    Dep::Node { seen, .. } => *seen = stamp,
                    Dep::Range { .. } => {}
                }
            }
            dep
        })
    }
}

/// Compare as reads arrive. A different stamp, a new target, or a
/// different length materializes the prefix once. Compare against the
/// original list even if the last settlement already patched a stamp.
pub(super) struct Recording<'a, K> {
    base: &'a Arc<Vec<Dep<K>>>,
    matched: usize,
    changed: Option<Observation>,
    owned: Option<Vec<Dep<K>>>,
}

impl<'a, K: Clone + Eq> Recording<'a, K> {
    pub(super) fn new(base: &'a Recorded<K>) -> Self {
        Self {
            base: &base.targets,
            matched: 0,
            changed: None,
            owned: None,
        }
    }

    pub(super) fn len(&self) -> usize {
        self.owned.as_ref().map_or(self.matched, Vec::len)
    }

    pub(super) fn previous(&self) -> Option<&Dep<K>> {
        self.base.get(self.len())
    }

    /// A borrowed key that still has the same observation never needs
    /// to be copied, even when the key itself owns heap storage.
    pub(super) fn point(&mut self, source: usize, key: &K, seen: Option<Stamp>) {
        if self.owned.is_none()
            && let Some(Dep::Row {
                source: old,
                key: prior,
                seen: stamp,
            }) = self.previous()
            && *old == source
            && prior == key
            && *stamp == seen
        {
            self.matched += 1;
            return;
        }
        self.push(Dep::Row {
            source,
            key: key.clone(),
            seen,
        });
    }

    #[inline]
    pub(super) fn push(&mut self, dep: Dep<K>) {
        if let Some(owned) = &mut self.owned {
            owned.push(dep);
            return;
        }
        if let Some(old) = self.previous() {
            if old == &dep {
                self.matched += 1;
                return;
            }
            let stamp = match &dep {
                Dep::Row { seen, .. } => *seen,
                Dep::Node { seen, .. } => Some(*seen),
                Dep::Range { .. } => None,
            };
            if let Some(stamp) = stamp
                && old.same_target(&dep)
                && let Some(change) =
                    Observation::record(self.changed, self.matched, self.base.len(), stamp)
            {
                self.changed = Some(change);
                self.matched += 1;
                return;
            }
        }
        let mut owned = Vec::with_capacity(self.base.len().max(self.matched + 1));
        owned.extend(
            self.prefix()
                .observed()
                .take(self.matched)
                .map(Cow::into_owned),
        );
        owned.push(dep);
        self.owned = Some(owned);
    }

    fn prefix(&self) -> Recorded<K> {
        Recorded {
            targets: self.base.clone(),
            changed: self.changed,
        }
    }

    /// The predicate was refreshed, but the remaining observations still hold.
    pub(super) fn retain_suffix(mut self, previous: &Recorded<K>) -> Recorded<K> {
        for dep in previous.observed().skip(self.len()) {
            self.push(dep.into_owned());
        }
        self.finish()
    }

    pub(super) fn finish(self) -> Recorded<K> {
        if let Some(mut owned) = self.owned {
            owned.shrink_to_fit();
            return owned.into();
        }
        let prefix = self.prefix();
        if self.matched == self.base.len() {
            prefix
        } else {
            prefix
                .observed()
                .take(self.matched)
                .map(Cow::into_owned)
                .collect::<Vec<_>>()
                .into()
        }
    }
}
