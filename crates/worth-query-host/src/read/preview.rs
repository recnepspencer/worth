//! The settled head of an action or merge, readable only while its
//! `inspect` runs: [`WorldRead`].

use std::marker::PhantomData;

use super::{PinnedCore, PinnedSnapshot};

#[doc = include_str!("preview.md")]
pub struct WorldRead<'a, P> {
    pub(crate) settled: &'a PinnedCore,
    program: PhantomData<fn(P) -> P>,
}

impl<'a, P> WorldRead<'a, P> {
    /// Borrow the same unpublished head for the inspection alone.
    #[inline]
    pub fn part<M: worth_query_decl::lowering::WorthPart>(&self) -> WorldRead<'a, M>
    where
        P: worth_query_decl::lowering::Contains<M>,
    {
        WorldRead {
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
