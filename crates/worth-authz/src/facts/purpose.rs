//! Purpose binding: why a session reads or acts, so an allow issued for
//! one purpose opens nothing to a session acting for another. A purpose is
//! the caller's own declaration, so it never lifts a deny.

/// One purpose a session declares and a grant may be bound to, such as
/// "billing" or "incident response". An application numbers its purposes
/// once; the number is persisted in every grant bound to it.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct PurposeId(u32);

impl PurposeId {
    pub const fn new(raw: u32) -> Self {
        Self(raw)
    }

    pub const fn get(self) -> u32 {
        self.0
    }

    /// Whether something bound to `bound` applies to an audience acting for
    /// `acting`: an unbound one applies to every purpose, a bound one only to
    /// an audience acting for exactly that purpose.
    pub fn admits(bound: Option<Self>, acting: Option<Self>) -> bool {
        bound.is_none_or(|purpose| acting == Some(purpose))
    }
}
