//! The settled head of an action or merge, readable only while its
//! `inspect` runs: [`WorldRead`].

use std::marker::PhantomData;

use super::{PinnedCore, ReadHead};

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
    fn as_view(&self) -> WorldRead<'_, P>;
}
impl<P> ReadSource<P> for ReadHead<P> {
    fn as_view(&self) -> WorldRead<'_, P> {
        WorldRead::lend(self)
    }
}
impl<P> ReadSource<P> for WorldRead<'_, P> {
    fn as_view(&self) -> WorldRead<'_, P> {
        WorldRead {
            settled: self.settled,
            program: PhantomData,
        }
    }
}
