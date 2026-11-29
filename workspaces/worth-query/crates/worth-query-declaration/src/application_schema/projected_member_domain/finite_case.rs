//! Typed finite cases use stable identifiers rather than Rust enum ordinals.
use super::ApplicationProjectedMemberDomainRef;
use crate::application_schema::ApplicationSchema;

pub trait FiniteCase: Copy + Eq + 'static {
    fn identifier(self) -> &'static str;
    fn from_identifier(identifier: &str) -> Option<Self>;
}

pub trait ApplicationProjectedDomain<Schema: ApplicationSchema>: Sized + 'static {
    type Carrier;
    type Case: FiniteCase;
    fn reference() -> ApplicationProjectedMemberDomainRef<Schema, Self, Self::Carrier>;
}
