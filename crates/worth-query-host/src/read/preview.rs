//! The settled head of an action or merge, readable only while its
//! `inspect` runs: [`PreviewSnapshot`].

use std::marker::PhantomData;

use super::{PinnedCore, PinnedSnapshot};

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
    pub(crate) fn lend(settled: &'a PinnedSnapshot<P>) -> Self {
        Self {
            settled: &settled.inner,
            program: PhantomData,
        }
    }
}
