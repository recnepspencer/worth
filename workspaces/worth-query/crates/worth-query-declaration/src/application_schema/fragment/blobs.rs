use crate::blobs::BlobField;

use super::{Aspect, Column, ColumnIdentity, ColumnKey, FieldSelection, Fragment};
use super::{OptionalRecordColumn, Record, RecordSelection};

/// The generated selector of a required or optional relational blob column.
pub trait BlobFieldColumnSelector: sealed::Sealed + Copy {
    type Entity;
    type WriteMarker;

    #[doc(hidden)]
    fn blob_column(self) -> ColumnIdentity;
}

mod sealed {
    pub trait Sealed {}
}

impl<K: ColumnKey<Value = BlobField>, Marker> sealed::Sealed for Column<K, Marker> {}
impl<K: ColumnKey<Value = BlobField>, Marker: 'static> BlobFieldColumnSelector for Column<K, Marker>
where
    <K::Fragment as Fragment>::Bindings: Record<<K::Aspect as Aspect>::Row>,
{
    type Entity = K::Entity;
    type WriteMarker = Marker;

    fn blob_column(self) -> ColumnIdentity {
        self.identity()
    }
}

impl<K: ColumnKey<Value = BlobField>> sealed::Sealed for OptionalRecordColumn<K> {}
impl<K: ColumnKey<Value = BlobField>> BlobFieldColumnSelector for OptionalRecordColumn<K>
where
    <K::Fragment as Fragment>::Bindings: Record<<K::Aspect as Aspect>::Row>,
{
    type Entity = K::Entity;
    type WriteMarker = K;

    fn blob_column(self) -> ColumnIdentity {
        FieldSelection::<K::Fragment, K::Entity, K::Aspect, BlobField>::from_proven_path(K::PATH)
            .identity()
    }
}
