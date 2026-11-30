//! A one-of value presents its active case as that case's own record row.
use super::super::{Aspect, DeclaredOneOf, Entity, Fragment, Record};

/// An exclusive enum that belongs to one fragment entity.
///
/// `#[derive(WorthQueryOneOf)]` with `fragment` and `entity` implements this.
/// `View::write_one_of` uses it to write the active case and clear its
/// siblings; the group comes from the value, so a caller names no marker.
pub trait WorthQueryOneOfValue<F: Fragment, E: Entity>: Sized + 'static {
    type Group: DeclaredOneOf<Row = Self, Fragment = F, Entity = E>;

    /// Presents the active case exactly once.
    fn visit_case<V: OneOfCaseVisitor<F>>(&self, visitor: V) -> V::Output;
}

/// Receives the active case of a [`WorthQueryOneOfValue`].
pub trait OneOfCaseVisitor<F: Fragment> {
    type Output;

    fn case<A: Aspect>(self, row: &A::Row) -> Self::Output
    where
        F::Bindings: Record<A::Row>;
}
