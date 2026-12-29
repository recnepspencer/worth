//! What one request's work refused, counted across every piece of it.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

/// The refusals a request's work made so far: a charge past a ceiling, or a
/// step after a stop, by whichever piece, handled or not. An owner that
/// keeps answers for other requests compares two readings taken around a
/// callback: when they differ, what the callback worked out may be only
/// part of an answer. Pieces running beside it count too, and so does an
/// attempt thrown away, so a difference never proves the callback saw one.
#[derive(Clone, Debug, Default)]
pub struct Refusals(Arc<AtomicU64>);

impl Refusals {
    /// How many there were.
    pub fn seen(&self) -> u64 {
        self.0.load(Ordering::Acquire)
    }

    pub(crate) fn count(&self) {
        self.0.fetch_add(1, Ordering::AcqRel);
    }
}
