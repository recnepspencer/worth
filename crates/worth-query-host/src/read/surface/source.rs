//! The only two sources of a borrowed read. Neither exposes the underlying
//! pin to a generic reader, even for the lifetime of a preview.
use crate::read::{PinnedCore, PinnedSnapshot, PreviewSnapshot};
use std::marker::PhantomData;

pub struct SnapshotCore<'a, P> {
    pub(super) inner: &'a PinnedCore,
    program: PhantomData<fn(P) -> P>,
}

impl<'a, P> SnapshotCore<'a, P> {
    fn new(inner: &'a PinnedCore) -> Self {
        Self {
            inner,
            program: PhantomData,
        }
    }
}

// v2-guard: law-trait
pub trait Source<P> {
    fn snapshot(&self) -> SnapshotCore<'_, P>;
}

impl<P> Source<P> for PinnedSnapshot<P> {
    fn snapshot(&self) -> SnapshotCore<'_, P> {
        SnapshotCore::new(&self.inner)
    }
}
impl<P> Source<P> for PreviewSnapshot<'_, P> {
    fn snapshot(&self) -> SnapshotCore<'_, P> {
        SnapshotCore::new(self.settled)
    }
}
