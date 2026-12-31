//! Implementation details named by declaration expansions.
pub use crate::decl::{__Emission, __EmptyAction};
pub use crate::field::{
    __DerivedFallback, __DerivedFieldMarker, __DerivedKind, __DerivedLayout, __DerivedProbe,
    __DerivedSlot, __DerivedValue,
};
pub use crate::key::__KeyRecord;
pub use crate::parts::Unpacked;
pub use crate::pending::{__LinkField, __LowerRow, __unbound, PendingRow, PendingValue, RowSink};
pub use crate::program::{
    __Used, __UsedQuestion, ListedIn, Listing, Member, PartAt, Place, ReadAt, ReadSlot, ScopeKind,
};

/// A diagnostic hint only. The sealed lookup verifies actual membership.
// v2-guard: law-trait
pub trait DeclarationList {
    const LIST: (&'static str, &'static str);
}

pub struct Placement<T>(std::marker::PhantomData<T>);

/// Handwritten declarations have no derive hint and use the trait checks alone.
// v2-guard: law-trait
pub trait Unmarked {
    const HINT: Option<(&'static str, &'static str)> = None;
}
impl<T> Unmarked for Placement<T> {}
impl<T: DeclarationList> Placement<T> {
    pub const HINT: Option<(&'static str, &'static str)> = Some(T::LIST);
}
