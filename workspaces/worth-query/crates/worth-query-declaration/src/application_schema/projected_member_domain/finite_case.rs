//! Typed finite cases use stable identifiers rather than Rust enum ordinals.
use super::ApplicationProjectedMemberDomainRef;
use crate::application_schema::ApplicationSchema;

pub trait FiniteCase: Copy + Eq + 'static {
    /// Authored roster used to lower a derived projected-domain declaration.
    /// Existing hand-written finite case selectors may declare their roster separately.
    const CASES: &'static [Self] = &[];

    fn identifier(self) -> &'static str;
    fn from_identifier(identifier: &str) -> Option<Self>;
}

pub trait ApplicationProjectedDomain<Schema: ApplicationSchema>: Sized + 'static {
    type Carrier;
    type Case: FiniteCase;
    fn reference() -> ApplicationProjectedMemberDomainRef<Schema, Self, Self::Carrier>;
}
