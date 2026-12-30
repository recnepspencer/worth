//! Ordered summaries for trees storing one summary per member.
use std::sync::Arc;
use worth_value::{summary_wire_bound, WorthSummary};

use crate::Summary;

/// The summary of an ordered run. Only the value goes on the wire. A
/// resident node also remembers short consecutive runs so moving a member
/// can repair two paths without recombining every sibling on both paths.
/// Runs hold plain S values, never child nodes or their caches.
#[derive(Clone, Debug)]
pub struct Folded<S: WorthSummary> {
    value: S,
    runs: Arc<[Run<S>]>,
}

#[derive(Clone, Debug)]
struct Run<S> {
    inputs: Arc<[S]>,
    value: S,
}

impl<S: WorthSummary> PartialEq for Folded<S> {
    fn eq(&self, other: &Self) -> bool {
        self.value == other.value
    }
}
impl<S: WorthSummary> Eq for Folded<S> {}

impl<S: WorthSummary> Folded<S> {
    /// Restore a child's cached summary from a page.
    pub fn new(value: S) -> Self {
        let _ = const { summary_wire_bound::<S>() };
        Self {
            value,
            runs: Arc::default(),
        }
    }

    pub fn value(&self) -> &S {
        &self.value
    }

    fn rebuild<'a>(values: impl Iterator<Item = &'a S>, previous: &[Self]) -> Self {
        if values.size_hint().0 > crate::kernel::MAX_WIDTH + 1 {
            // A bulk edit is about to split this transient body. Do not
            // retain or search a cache proportional to the batch size.
            return Self::new(
                values
                    .cloned()
                    .reduce(|a, b| a.combine(&b))
                    .unwrap_or_else(S::empty),
            );
        }
        let inputs: Vec<_> = values.collect();
        let mut rest = inputs.as_slice();
        let mut runs = Vec::new();
        // A matching run may shift by one when a leaf is inserted or
        // deleted. Compare its complete inputs, never a hash or just keys.
        let reuse = |tail: &[&S]| {
            previous.iter().flat_map(|old| old.runs.iter()).find(|run| {
                run.inputs.len() >= 3
                    && run.inputs.len() <= tail.len()
                    && run
                        .inputs
                        .iter()
                        .eq(tail.iter().copied().take(run.inputs.len()))
            })
        };
        while !rest.is_empty() {
            let run = if let Some(old) = reuse(rest) {
                old.clone()
            } else {
                let width = (1..rest.len().min(4))
                    .find(|&n| rest.get(n..).is_some_and(|tail| reuse(tail).is_some()))
                    .unwrap_or(rest.len().min(4));
                let inputs: Arc<[_]> = rest.iter().copied().take(width).cloned().collect();
                let value = inputs
                    .iter()
                    .cloned()
                    .reduce(|a, b| a.combine(&b))
                    .unwrap_or_else(S::empty);
                Run { inputs, value }
            };
            rest = rest.split_at(run.inputs.len()).1;
            runs.push(run);
        }
        let value = runs
            .iter()
            .map(|run| run.value.clone())
            .reduce(|a, b| a.combine(&b))
            .unwrap_or_else(S::empty);
        Self {
            value,
            runs: runs.into(),
        }
    }
}

impl<K, S: WorthSummary> Summary<K, S> for Folded<S> {
    const REUSE_RUNS: bool = true;

    fn empty() -> Self {
        Self::new(S::empty())
    }
    fn entry(_: &K, value: &S) -> Self {
        Self::new(value.clone())
    }
    fn combine(&self, right: &Self) -> Self {
        Self::new(self.value.combine(&right.value))
    }

    fn rebuild_leaf(entries: &[(K, S)], previous: &[Self]) -> Self {
        Self::rebuild(entries.iter().map(|(_, value)| value), previous)
    }

    fn rebuild_branch<'a>(children: impl Iterator<Item = &'a Self>, previous: &[Self]) -> Self
    where
        Self: 'a,
    {
        Self::rebuild(children.map(Self::value), previous)
    }
}
