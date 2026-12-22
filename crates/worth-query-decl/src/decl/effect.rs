//! Effects: the messages a program sends.

use std::any::TypeId;

/// One message type a program sends. Its destination and operation belong
/// to the host; which worker delivers it is no part of the program.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EffectDecl(TypeId);

impl EffectDecl {
    pub const fn of<E: 'static>() -> Self {
        Self(TypeId::of::<E>())
    }
}
