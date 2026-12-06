//! Exact scalar column lists generated from the same record declaration as the selectors.
use super::{Entity, Fragment, RecordSelection, Scalar};

#[doc(hidden)]
pub trait RecordWriteBundle {
    type Fragment: Fragment;
    type Entity: Entity;

    fn initializable_columns<V: RecordWriteColumns<Self::Fragment, Self::Entity>>(visitor: V) -> V;
    fn writable_columns<V: RecordWriteColumns<Self::Fragment, Self::Entity>>(visitor: V) -> V;
}

/// The fragment and entity bounds apply to each selection in a bundle.
#[doc(hidden)]
pub trait RecordWriteColumns<F: Fragment, E: Entity>: Sized {
    fn column<Field: RecordSelection<Fragment = F, Entity = E>>(self, field: Field) -> Self;

    fn writable_column<Field: RecordSelection<Fragment = F, Entity = E>>(self, field: Field) -> Self
    where
        F::Bindings: Scalar<Field::Value>,
    {
        if <F::Bindings as Scalar<Field::Value>>::WRITABLE {
            self.column(field)
        } else {
            self
        }
    }
}
