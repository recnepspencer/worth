//! The order in which an edit's downstream features are refreshed.
//!
//! A pure schedule over the links an edit can reach. It names a feature only
//! once every reachable source of that feature has settled, so a feature
//! reached along several paths is refreshed once, after all of them. Ties go
//! to the smallest key, so the same links always give the same order.
use std::collections::{BTreeMap, BTreeSet};

use super::ordinary_read::feature_links::WorthQueryFeatureLinks;

/// Whether a feature produces something else than it did before the edit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryFeatureOutputChange {
    Changed,
    Unchanged,
}

/// One edit's refresh, settled one feature at a time.
///
/// Complexity: a whole schedule is O((features + links) log features).
pub struct WorthQueryFeatureRefreshSchedule<Key> {
    consumers: BTreeMap<Key, Vec<Key>>,
    /// The unsettled features, each with how many sources it waits for.
    waiting: BTreeMap<Key, usize>,
    /// The unsettled features waiting for nothing.
    ready: BTreeSet<Key>,
    /// The features to refresh once they are ready.
    dirty: BTreeSet<Key>,
    /// The features whose output the edit itself changed.
    edited: BTreeSet<Key>,
}

impl<Key: Ord + Clone> WorthQueryFeatureRefreshSchedule<Key> {
    /// Schedules `links` after an edit changed the outputs of `edited`.
    /// `relinked` gained or lost a source, and is refreshed whatever its
    /// remaining sources do.
    pub fn new(
        links: &WorthQueryFeatureLinks<Key>,
        edited: BTreeSet<Key>,
        relinked: BTreeSet<Key>,
    ) -> Self {
        let mut waiting: BTreeMap<_, _> = links.features().map(|key| (key.clone(), 0)).collect();
        let mut consumers = BTreeMap::<Key, Vec<Key>>::new();
        for (consumer, source) in links.links() {
            waiting.entry(source.clone()).or_default();
            *waiting.entry(consumer.clone()).or_default() += 1;
            let dependents = consumers.entry(source.clone()).or_default();
            dependents.push(consumer.clone());
        }
        let ready = waiting
            .iter()
            .filter(|(_, sources)| **sources == 0)
            .map(|(key, _)| key.clone())
            .collect();
        Self {
            consumers,
            waiting,
            ready,
            dirty: relinked,
            edited,
        }
    }

    /// The next feature to refresh. The caller refreshes and settles it before
    /// asking again.
    pub fn next_refresh(&mut self) -> Option<Key> {
        while let Some(key) = self.ready.pop_first() {
            if self.dirty.remove(&key) {
                return Some(key);
            }
            self.settle(&key, WorthQueryFeatureOutputChange::Unchanged);
        }
        None
    }

    /// Records what refreshing `key` did to its output. A feature the edit
    /// itself changed stays changed, whatever its refresh did.
    pub fn settle(&mut self, key: &Key, change: WorthQueryFeatureOutputChange) {
        let changed = change == WorthQueryFeatureOutputChange::Changed || self.edited.contains(key);
        self.waiting.remove(key);
        for consumer in self.consumers.remove(key).unwrap_or_default() {
            if changed {
                self.dirty.insert(consumer.clone());
            }
            if let Some(sources) = self.waiting.get_mut(&consumer) {
                *sources -= 1;
                if *sources == 0 {
                    self.ready.insert(consumer);
                }
            }
        }
    }

    /// Whether every feature settled. Only links that form a cycle never do.
    pub fn is_settled(&self) -> bool {
        self.waiting.is_empty()
    }
}
