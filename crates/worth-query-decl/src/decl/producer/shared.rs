use super::{TypeFingerprint, WorthBinaryValue};
use std::any::TypeId;
/// The complete input of a pure calculation shared by settled writers.
/// Its binary namespace identifies the calculation. Bump VERSION when
/// its meaning changes. An output can include a deterministic refusal.
// v2-guard: law-trait
pub trait WorthShared: WorthBinaryValue + 'static {
    type Output: WorthBinaryValue + 'static;
    const VERSION: u16;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
// v2-guard: plain-data
pub struct SharedDecl {
    pub input: TypeFingerprint,
    pub output: TypeFingerprint,
    pub version: u16,
    implementation: TypeId,
}

impl SharedDecl {
    pub const fn of<Q: WorthShared>() -> Self {
        assert!(
            Q::VERSION != 0,
            "a shared evaluation needs a positive version"
        );
        Self {
            input: Q::FINGERPRINT,
            output: Q::Output::FINGERPRINT,
            version: Q::VERSION,
            implementation: TypeId::of::<Q>(),
        }
    }
}
