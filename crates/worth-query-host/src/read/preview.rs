//! The settled head of an action or merge, readable only while its
//! `inspect` runs: [`PreviewSnapshot`].

use super::PinnedSnapshot;

#[doc = include_str!("preview.md")]
pub struct PreviewSnapshot<'a, P> {
    pub(crate) settled: &'a PinnedSnapshot<P>,
}

impl<'a, P> PreviewSnapshot<'a, P> {
    #[inline]
    pub(crate) fn lend(settled: &'a PinnedSnapshot<P>) -> Self {
        Self { settled }
    }
}
