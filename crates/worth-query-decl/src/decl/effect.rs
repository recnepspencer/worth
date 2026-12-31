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

/// An inline provider message. Declare the payload with `WorthBinaryValue`
/// and list it in the `effects` of the program that sends it.
/// Include an operation-specific identifier in the payload when identical
/// messages must have distinct idempotency keys.
// v2-guard: law-trait
pub trait WorthEffect: crate::WorthBinaryValue + 'static {
    const DESTINATION: u64;
    const OPERATION: u64;
}
