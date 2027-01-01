//! The settled head of an action or merge, readable only while its
//! `inspect` runs: [`PreviewSnapshot`].

use std::marker::PhantomData;

use super::{PinnedCore, ReadHead};

#[doc = include_str!("preview.md")]
pub struct PreviewSnapshot<'a, P> {
    pub(crate) settled: &'a PinnedCore,
    program: PhantomData<fn(P) -> P>,
}

impl<'a, P> PreviewSnapshot<'a, P> {
    /// Borrow the same unpublished head for the inspection alone.
    #[inline]
    pub fn part<M: worth_query_decl::lowering::WorthPart>(&self) -> PreviewSnapshot<'a, M>
    where
        P: worth_query_decl::lowering::Contains<M>,
    {
        PreviewSnapshot {
            settled: self.settled,
            program: PhantomData,
        }
    }

    #[inline]
    pub(crate) fn lend(settled: &'a ReadHead<P>) -> Self {
        Self {
            settled: &settled.inner,
            program: PhantomData,
        }
    }
}

/// Borrow a published or preview head without extending its lifetime.
// v2-guard: law-trait
pub trait ReadSource<P> {
    fn as_view(&self) -> PreviewSnapshot<'_, P>;
}
impl<P> ReadSource<P> for ReadHead<P> {
    fn as_view(&self) -> PreviewSnapshot<'_, P> {
        PreviewSnapshot::lend(self)
    }
}
impl<P> ReadSource<P> for PreviewSnapshot<'_, P> {
    fn as_view(&self) -> PreviewSnapshot<'_, P> {
        PreviewSnapshot {
            settled: self.settled,
            program: PhantomData,
        }
    }
}
