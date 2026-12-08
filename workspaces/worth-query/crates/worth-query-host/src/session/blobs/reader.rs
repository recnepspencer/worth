use crate::application_home::storage::{BlobError, BlobReader};
use std::io::{self, Read, Seek, SeekFrom};
use std::ops::Range;
use worth_query_declaration::facade::application_schema::{
    fragment::RecordSelection, ApplicationEncodedScalarValue,
};
use worth_query_declaration::facade::blobs::{BlobFieldBinding, BlobFieldColumnSelector};
use worth_runtime_world::facade::BlobRef;

use super::{object_key, staging_namespace, BlobAccessDenial, SessionBlobs};
use crate::application_home::branch_catalog::inspect::disclosed_blob_field;
use crate::program::InstallableProgram;
use crate::session::WorthQuerySessionSnapshot;

/// A reader of the immutable blob selected through a disclosed entity field.
pub struct AuthorizedBlobReader<'home> {
    reader: BlobReader<'home>,
    reference: BlobRef,
}

impl AuthorizedBlobReader<'_> {
    pub fn reference(&self) -> &BlobRef {
        &self.reference
    }

    pub fn read_range(&mut self, range: Range<u64>, output: &mut [u8]) -> Result<usize, BlobError> {
        self.reader.read_range(range, output)
    }
}

impl Read for AuthorizedBlobReader<'_> {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        self.reader.read(output)
    }
}

impl Seek for AuthorizedBlobReader<'_> {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        self.reader.seek(position)
    }
}

impl<'home, P: InstallableProgram> SessionBlobs<'_, 'home, P> {
    /// Opens the blob a field currently selects, using the entity's unique key.
    pub fn open_field_read<Key, Field>(
        &self,
        entity_key: (Key, Key::Value),
        field: Field,
    ) -> Result<AuthorizedBlobReader<'home>, BlobAccessDenial>
    where
        Key: RecordSelection,
        Field: BlobFieldColumnSelector<Entity = Key::Entity>,
    {
        let snapshot = self
            .session
            .pin_snapshot()
            .map_err(|_| BlobAccessDenial::FieldUnavailable)?;
        snapshot.open_field_read(entity_key, field)
    }
}

impl<'home, P: InstallableProgram> WorthQuerySessionSnapshot<'_, 'home, P::Schema, P> {
    /// Opens the blob the pinned field selects, under current disclosure.
    pub fn open_field_read<Key, Field>(
        &self,
        entity_key: (Key, Key::Value),
        field: Field,
    ) -> Result<AuthorizedBlobReader<'home>, BlobAccessDenial>
    where
        Key: RecordSelection,
        Field: BlobFieldColumnSelector<Entity = Key::Entity>,
    {
        let (key_column, key) = entity_key;
        let key = ApplicationEncodedScalarValue::<Key::Binding>::try_new(key)
            .map_err(|_| BlobAccessDenial::FieldUnavailable)?;
        let blob = disclosed_blob_field(
            self,
            field.blob_column(),
            key_column.identity(),
            key.as_foundational_value(),
        )
        .map_err(|_| BlobAccessDenial::FieldUnavailable)?;
        let object = *BlobFieldBinding::stored_object(&blob);
        let global = self
            .session
            .home
            .global()
            .ok_or(BlobAccessDenial::FieldUnavailable)?;
        let committed = global
            .world()
            .blob_staging()
            .readmit_selected_field(object, blob.digest(), blob.byte_len())
            .map_err(|_| BlobAccessDenial::FieldUnavailable)?;
        let home = self
            .session
            .home()
            .ok_or(BlobAccessDenial::FieldUnavailable)?;
        global.world().blob_staging().note_blob_reader_open();
        let reader = home
            .relational_blob_store()?
            .open_read(&staging_namespace(), &object_key(&object))?
            .ok_or(BlobAccessDenial::FieldUnavailable)?;
        let head = reader.head();
        if head.etag.bytes() != committed.digest() || head.byte_len != committed.byte_len() {
            return Err(BlobError::StorageUnavailable.into());
        }
        Ok(AuthorizedBlobReader {
            reader,
            reference: committed,
        })
    }
}
