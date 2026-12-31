//! Effects: the messages a program sends.

use std::any::TypeId;

/// One message type a program sends. Its destination and operation belong
/// to the host; which worker delivers it is no part of the program.
#[derive(Clone, Copy, Debug)]
pub struct EffectDecl {
    id: TypeId,
    lane: Option<(u64, u64)>,
}

impl PartialEq for EffectDecl {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Eq for EffectDecl {}

impl EffectDecl {
    pub const fn of<E: 'static>() -> Self {
        Self {
            id: TypeId::of::<E>(),
            lane: None,
        }
    }

    pub const fn of_effect<E: WorthEffect>() -> Self {
        Self {
            id: TypeId::of::<E>(),
            lane: Some((E::DESTINATION, E::OPERATION)),
        }
    }

    pub const fn lane(self) -> Option<(u64, u64)> {
        self.lane
    }
}

/// An inline provider message. Declare the payload with `WorthBinaryValue`
/// and list it in the `effects` of the program that sends it.
/// Include an operation-specific identifier in the payload when identical
/// messages must have distinct idempotency keys.
// v2-guard: law-trait
pub trait WorthEffect: crate::WorthBinaryValue + 'static {
    const DESTINATION: u64;
    const OPERATION: u64;
}
