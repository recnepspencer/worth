//! Index declarations. Every index is a derived structure fed by row changes.

use std::sync::Arc;

use worth_id::SchemaAspectId;
use worth_value::{BlobRef, Value};

use crate::pages::Pages;
use crate::Error;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IndexDecl {
    /// One measured contribution per live child. The schema owns the output.
    GroupSum {
        aspect: SchemaAspectId,
        sources: [SchemaAspectId; 3],
        unit: &'static str,
    },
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
            Self::GroupSum { aspect, .. }
            | Self::Ordered { aspect, .. }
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

    /// Visit verified chunks in order, including during cold replay. A key
    /// derived from a prefix still requires verification of every later chunk.
    pub fn visit_blob(&self, blob: &BlobRef, mut visit: impl FnMut(&[u8])) -> Result<(), Error> {
        self.pages.visit_blob(blob, |bytes| {
            visit(bytes);
            Ok(())
        })
    }

    /// Extractors requiring a contiguous slice accept at most 4 MiB.
    /// Use visit_blob to derive keys from larger attachments.
    pub fn blob(&self, blob: &BlobRef) -> Result<Vec<u8>, Error> {
        const LIMIT: u64 = 4 << 20;
        let check = |bytes| {
            if bytes > LIMIT {
                Err(worth_store::Error::TooLarge {
                    bytes,
                    limit: LIMIT,
                })
            } else {
                Ok(())
            }
        };
        check(blob.length())?;
        let mut bytes = Vec::new();
        self.pages.visit_blob(blob, |chunk| {
            check(worth_id::usize_to_u64(bytes.len() + chunk.len()))?;
            bytes.extend_from_slice(chunk);
            Ok(())
        })?;
        Ok(bytes)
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

pub(super) fn validate(catalog: &super::Catalog) -> Result<(), Error> {
    let aspect = |id: &SchemaAspectId| catalog.aspects.get(id).ok_or(Error::UnknownAspect(*id));
    for index in &catalog.indexes {
        let decl = aspect(&index.aspect())?;
        let fits = match *index {
            IndexDecl::Ordered { field, .. } | IndexDecl::Text { field, .. } => {
                field < decl.width()
            }
            IndexDecl::GroupSum { .. } => decl.width() == 3,
            IndexDecl::Spatial { .. } => decl.width() >= 6,
            IndexDecl::Arena { .. } | IndexDecl::Multikey { .. } => decl.width() >= 1,
            IndexDecl::Interval { low, high, .. } => low < decl.width() && high < decl.width(),
        };
        if !fits {
            return Err(Error::Schema(
                "an index names fields its aspect does not have",
            ));
        }
    }
    Ok(())
}
