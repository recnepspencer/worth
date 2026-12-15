//! Index declarations. Every index is a derived structure fed by row changes.

use std::collections::BTreeMap;
use std::sync::Arc;

use worth_id::SchemaAspectId;
use worth_store::{BlobId, BlobStore};
use worth_value::{BlobRef, InlineBytes, Value};

use super::IndexDecl;
use crate::pages::Pages;
use crate::Error;

/// The content of the blobs a commit's producers attached, by reference,
/// while the commit is unpublished and its blobs not yet stored.
pub(crate) type Staged = BTreeMap<BlobRef, InlineBytes>;

/// Where an extractor reads a blob: the content a commit staged, then a
/// preview's overlay of the home's blobs, then the home's blob store.
#[derive(Clone, Copy)]
pub(crate) struct Blobs<'a> {
    staged: Option<&'a Staged>,
    overlay: Option<&'a BlobStore>,
    pages: &'a Pages,
}

impl<'a> Blobs<'a> {
    /// The blobs the home has stored.
    pub(crate) fn stored(pages: &'a Pages) -> Self {
        Self {
            staged: None,
            overlay: None,
            pages,
        }
    }

    /// Also the content `staged`, ahead of the store.
    pub(crate) fn staged(self, staged: &'a Staged) -> Self {
        Self {
            staged: Some(staged),
            ..self
        }
    }

    /// Also the blobs `overlay` holds, ahead of the store.
    pub(crate) fn overlaid(self, overlay: Option<&'a BlobStore>) -> Self {
        Self { overlay, ..self }
    }

    fn read(&self, blob: &BlobRef) -> Result<Vec<u8>, Error> {
        if let Some(content) = self.staged.and_then(|staged| staged.get(blob)) {
            return Ok(content.as_bytes().to_vec());
        }
        let id = BlobId::from_bytes(blob.chunk_root());
        match self.overlay {
            Some(overlay) if overlay.contains(id)? => Ok(overlay.read_all(id)?),
            _ => self.pages.blob(blob),
        }
    }
}

/// What an [`Extractor`] reads: one row's fields, and the bytes of any blob
/// they refer to.
pub struct ExtractInput<'a> {
    fields: &'a [Value],
    blobs: Blobs<'a>,
}

impl<'a> ExtractInput<'a> {
    pub(crate) fn new(fields: &'a [Value], blobs: Blobs<'a>) -> Self {
        Self { fields, blobs }
    }

    pub fn fields(&self) -> &'a [Value] {
        self.fields
    }

    /// The bytes `blob` refers to: content the commit being settled
    /// attached and has not yet stored, or else from the home's blob store.
    pub fn blob(&self, blob: &BlobRef) -> Result<Vec<u8>, Error> {
        self.blobs.read(blob)
    }
}

type Extract = dyn Fn(&ExtractInput<'_>) -> Result<Vec<Value>, Error> + Send + Sync;

/// A pure function from one row to the keys a multikey index posts it
/// under, or the text a BM25 index tokenizes. It must answer the same for
/// the same fields and blob bytes, so an index fed incrementally equals
/// one built afresh.
#[derive(Clone)]
pub struct Extractor {
    extract: Arc<Extract>,
    pub(crate) binding: Option<[u8; 32]>,
}

impl Extractor {
    pub fn binding(&self) -> Option<[u8; 32]> {
        self.binding
    }

    pub fn new(
        extract: impl Fn(&ExtractInput<'_>) -> Result<Vec<Value>, Error> + Send + Sync + 'static,
    ) -> Self {
        Self {
            extract: Arc::new(extract),
            binding: None,
        }
    }

    /// Bind the front door's declared extractor and output type to stored keys.
    pub fn with_binding(mut self, binding: [u8; 32]) -> Self {
        self.binding = Some(binding);
        self
    }

    pub(crate) fn extract(&self, input: &ExtractInput<'_>) -> Result<Vec<Value>, Error> {
        (self.extract)(input)
    }
}

impl super::Schema {
    pub(crate) fn index_owner(&self, aspect: SchemaAspectId) -> Option<SchemaAspectId> {
        self.0.index_owners.get(&aspect).copied()
    }

    pub fn indexes(&self) -> &[IndexDecl] {
        &self.0.indexes
    }

    /// The extractor feeding `aspect`'s multikey and text indexes, if any.
    pub fn extractor(&self, aspect: SchemaAspectId) -> Option<&Extractor> {
        self.0.extractors.get(&aspect)
    }
}

impl super::SchemaBuilder {
    /// Maintain owner partitions for this index using the row's ownership aspect.
    pub fn partition_index(mut self, aspect: SchemaAspectId, owner: SchemaAspectId) -> Self {
        self.0.index_owners.insert(aspect, owner);
        self
    }

    pub fn index(mut self, index: IndexDecl) -> Self {
        self.0.indexes.push(index);
        self
    }

    /// Feeds `aspect`'s multikey and text indexes through `extractor`
    /// instead of its fields as stored.
    pub fn extract(mut self, aspect: SchemaAspectId, extractor: Extractor) -> Self {
        self.0.extractors.insert(aspect, extractor);
        self
    }
}
