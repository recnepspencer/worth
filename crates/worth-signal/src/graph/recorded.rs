//! A fork shares an ordered dependency list. A fanout typically changes
//! one point stamp per reader. Keep that observation inline against the
//! shared list, never chaining patches or moving reverse-index entries.

use std::borrow::Cow;
use std::num::NonZeroU32;
use std::sync::Arc;

use worth_id::{u32_to_usize, CommitSeq, RecoveryEpoch, Stamp};

use super::dependency::Dep;

#[derive(Clone, Copy)]
struct Observation {
    ordinal: NonZeroU32,
    epoch: RecoveryEpoch,
    seq: CommitSeq,
}

impl Observation {
    fn index(self) -> usize {
        u32_to_usize(self.ordinal.get() - 1)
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
            if let Some(change) = self.changed.filter(|c| c.index() == at) {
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

/// Compare as reads arrive. A second difference, a new target, or a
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
            if self.changed.is_none()
                && let Some(stamp) = stamp
                && old.same_target(&dep)
                && let Some(ordinal) = u32::try_from(self.matched + 1)
                    .ok()
                    .and_then(NonZeroU32::new)
            {
                self.changed = Some(Observation {
                    ordinal,
                    epoch: stamp.epoch(),
                    seq: stamp.seq(),
                });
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
