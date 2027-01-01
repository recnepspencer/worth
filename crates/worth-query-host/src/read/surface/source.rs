//! The three sources of a borrowed read (`PinnedSnapshot`, `WorldRead`,
//! and `Confined`). None exposes the underlying pin to a generic reader.
use crate::read::answers::{Confined, ConfinedCore};
use crate::read::{PinnedCore, PinnedSnapshot, WorldRead};

pub enum Door<'a> {
    Pin(&'a PinnedCore),
    Confined(ConfinedCore<'a>),
}

// v2-guard: law-trait
pub trait Source<P> {
    #[doc(hidden)]
    fn door(&self) -> Door<'_>;
}

impl<P> Source<P> for PinnedSnapshot<P> {
    fn door(&self) -> Door<'_> {
        Door::Pin(&self.inner)
    }
}

impl<P> Source<P> for WorldRead<'_, P> {
    fn door(&self) -> Door<'_> {
        Door::Pin(self.settled)
    }
}

impl<P, W> Source<P> for Confined<'_, P, W> {
    fn door(&self) -> Door<'_> {
        Door::Confined(self.inner)
    }
}
