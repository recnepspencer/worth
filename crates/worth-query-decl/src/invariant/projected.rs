//! The rows a gate reaches along a path it follows, as their owner
//! released them: that each is there, and its public projections.

use super::follow::FollowPath;
use super::rows::{Row, ScopeRows};
use crate::decl::WorthEntity;
use crate::field::FieldType;
use crate::row::declared_field;
use crate::row::FieldRef;
use crate::{EntityRef, Error};

impl<'a, E: WorthEntity> Row<'a, E> {
    /// The rows this row reaches at the end of `path`, in id order and each
    /// once, whoever owns them. Refused unless the gate lists
    /// [`path.follow()`](FollowPath::follow) in
    /// [`WorthGate::FOLLOWS`](crate::invariant::WorthGate::FOLLOWS).
    pub fn projected<N: WorthEntity>(
        &self,
        path: FollowPath<E, N>,
    ) -> Result<Projected<'a, N>, Error> {
        self.followed(path.decl(), true).map(Projected)
    }
}

/// The rows of `N` a gated row reaches.
pub struct Projected<'a, N>(ScopeRows<'a, N>);

impl<'a, N: WorthEntity> Projected<'a, N> {
    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = ProjectedRow<'a, N>> + 'a {
        self.0.iter().map(ProjectedRow)
    }
}

/// One reached row: its identity and its `public_projection` fields.
///
/// A gate's verdict reaches whoever moves the ref, so reading any other
/// field of a row the gate does not own does not compile:
///
/// ```compile_fail
/// use worth_query_decl::lowering::ProjectedRow;
/// use worth_query_decl::{Error, WorthEntity};
///
/// #[derive(WorthEntity)]
/// #[worth(name = "docs.solid")]
/// struct Solid {
///     #[worth(public_projection)]
///     ready: bool,
///     cost: u64,
/// }
///
/// fn leak(solid: &ProjectedRow<'_, Solid>) -> Result<u64, Error> {
///     solid.get(Solid::COST)
/// }
/// # fn main() { let _: fn(&ProjectedRow<'_, Solid>) -> _ = leak; }
/// ```
///
/// The released field does:
///
/// ```
/// use worth_query_decl::lowering::ProjectedRow;
/// use worth_query_decl::{Error, WorthEntity};
///
/// #[derive(WorthEntity)]
/// #[worth(name = "docs.solid")]
/// struct Solid {
///     #[worth(public_projection)]
///     ready: bool,
///     cost: u64,
/// }
///
/// fn ready(solid: &ProjectedRow<'_, Solid>) -> Result<bool, Error> {
///     solid.get(Solid::READY)
/// }
/// # fn main() { let _: fn(&ProjectedRow<'_, Solid>) -> _ = ready; }
/// ```
pub struct ProjectedRow<'a, N>(Row<'a, N>);

impl<N: WorthEntity> ProjectedRow<'_, N> {
    pub fn id(&self) -> EntityRef<N> {
        self.0.id()
    }

    /// The value of a field `N` declares `public_projection`.
    pub fn get<T: FieldType, I: crate::row::FieldMarker>(
        &self,
        field: FieldRef<N, T, I>,
    ) -> Result<T, Error> {
        const {
            assert!(
                matches!(declared_field::<N>(I::POSITION), Some(field) if field.is_public_projection()),
                "a gate reads only `public_projection` fields of a row it follows; name one by its generated constant"
            )
        }
        self.0.get(field)
    }
}
