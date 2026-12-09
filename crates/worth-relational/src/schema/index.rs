//! Index declarations. Every index is a derived structure fed by row changes.

use std::sync::Arc;

use worth_id::SchemaAspectId;
use worth_value::{BlobRef, Value};

use crate::pages::Pages;
use crate::Error;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IndexDecl {
    /// Entities ordered by one field of an aspect.
    Ordered {
        aspect: SchemaAspectId,
        field: usize,
    },
    /// A hierarchical-grid spatial index over an aspect whose first six
    /// fields are `Int` box corners `min x, y, z, max x, y, z`.
    Spatial { aspect: SchemaAspectId },
    /// A scope-partitioned BM25 corpus over one `Text` field, or over the
    /// text the aspect's [`Extractor`] yields.
    Text {
        aspect: SchemaAspectId,
        field: usize,
    },
    /// A dense per-cluster arena of an aspect's `Int` fields, by entity slot.
    Arena { aspect: SchemaAspectId },
    /// Closed intervals from field `low` to field `high` of an aspect, each
    /// found by any point it contains.
    Interval {
        aspect: SchemaAspectId,
        low: usize,
        high: usize,
    },
    /// Posting lists of every key a row yields: each of its field values,
    /// or the keys the aspect's [`Extractor`] yields.
    Multikey { aspect: SchemaAspectId },
}

impl IndexDecl {
    pub fn aspect(&self) -> SchemaAspectId {
        match *self {
            Self::Ordered { aspect, .. }
            | Self::Spatial { aspect }
            | Self::Text { aspect, .. }
            | Self::Arena { aspect }
            | Self::Interval { aspect, .. }
            | Self::Multikey { aspect } => aspect,
        }
    }
}

/// What an [`Extractor`] reads: one row's fields, and the bytes of any blob
/// they refer to.
pub struct ExtractInput<'a> {
    fields: &'a [Value],
    pages: &'a Pages,
}

impl<'a> ExtractInput<'a> {
    pub(crate) fn new(fields: &'a [Value], pages: &'a Pages) -> Self {
        Self { fields, pages }
    }

    pub fn fields(&self) -> &'a [Value] {
        self.fields
    }

    /// The bytes `blob` refers to, from the home's blob store.
    pub fn blob(&self, blob: &BlobRef) -> Result<Vec<u8>, Error> {
        self.pages.blob(blob)
    }
}

type Extract = dyn Fn(&ExtractInput<'_>) -> Result<Vec<Value>, Error> + Send + Sync;

/// A pure function from one row to the keys a multikey index posts it
/// under, or the text a BM25 index tokenizes. It must answer the same for
/// the same fields and blob bytes, so an index fed incrementally equals
/// one built afresh.
#[derive(Clone)]
pub struct Extractor(Arc<Extract>);

impl Extractor {
    pub fn new(
        extract: impl Fn(&ExtractInput<'_>) -> Result<Vec<Value>, Error> + Send + Sync + 'static,
    ) -> Self {
        Self(Arc::new(extract))
    }

    pub(crate) fn extract(&self, input: &ExtractInput<'_>) -> Result<Vec<Value>, Error> {
        (self.0)(input)
    }
}
