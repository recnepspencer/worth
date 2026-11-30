//! Members whose one declaration already names their fragment and entity.
use super::{Aspect, AspectSelection, Entity, Fragment, In, OneOf};

/// An aspect whose declaration names its owning fragment and entity.
///
/// `#[derive(WorthQueryRecord)]` with `fragment` and `entity` implements this
/// on the aspect marker, so `reads_records`, `writes_records` and `removes`
/// access clauses can name the marker alone. It grants nothing: membership is
/// still proved by [`In`] and operation access is still installed.
pub trait DeclaredAspect: Aspect {
    type Fragment: Fragment;
    type Entity: Entity;
}

/// A one-of group whose declaration names its owning fragment and entity.
///
/// `#[derive(WorthQueryOneOf)]` with `fragment` and `entity` implements this
/// on the group marker, so `reads_one_of` and `writes_one_of` access clauses
/// and one-of query projections can name the group alone.
pub trait DeclaredOneOf: OneOf {
    /// The declared group identifier used in denials.
    const NAME: &'static str;

    type Fragment: Fragment;
    type Entity: Entity;
}

/// Selects a declared aspect through its real top-down membership.
pub fn declared_aspect<A, EP, AP>() -> AspectSelection<A::Fragment, A::Entity, A>
where
    A: DeclaredAspect + In<<A::Fragment as Fragment>::Members, (EP, AP), (A::Fragment, A::Entity)>,
{
    AspectSelection::member()
}
