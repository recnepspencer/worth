//! Index declarations. Every index is a derived structure fed by row changes.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use worth_id::SchemaAspectId;
use worth_value::{BlobRef, Value};

use super::IndexDecl;
use crate::pages::Pages;
use crate::Error;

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

/// Bound after all synthetic declarations have been installed. Positions
/// retain declaration order, including multiple fields of one aspect.
#[derive(Default)]
pub(crate) struct IndexDispatch {
    slots: BTreeMap<SchemaAspectId, Vec<usize>>,
    prefix: BTreeMap<SchemaAspectId, BTreeSet<SchemaAspectId>>,
    timed: BTreeMap<SchemaAspectId, Vec<SchemaAspectId>>,
    owned: BTreeMap<SchemaAspectId, Vec<SchemaAspectId>>,
}

impl IndexDispatch {
    pub(super) fn bind(catalog: &super::Catalog) -> Result<Self, Error> {
        let mut dispatch = Self::default();
        for (position, decl) in catalog.indexes.iter().enumerate() {
            let aspect = decl.aspect();
            dispatch.slots.entry(aspect).or_default().push(position);
            if decl.probeable() {
                let index = catalog
                    .aspects
                    .get(&aspect)
                    .ok_or(Error::UnknownAspect(aspect))?;
                // A reduction consumes the settled projection itself. Feeding
                // its individual inputs would expose a partial member.
                if index.group_slot().is_some() {
                    if let Some(&deadline) = catalog.deadlines.get(&index.table()) {
                        dispatch.timed.entry(deadline).or_default().push(aspect);
                    }
                    dispatch.prefix.entry(aspect).or_default().insert(aspect);
                    continue;
                }
                let sources = std::iter::once(&aspect)
                    .chain(index.index_sources())
                    .chain(catalog.index_owners.get(&aspect));
                for &source in sources {
                    dispatch.prefix.entry(source).or_default().insert(aspect);
                }
            }
        }
        for (&aspect, &owner) in &catalog.index_owners {
            if dispatch.slots.contains_key(&aspect) {
                dispatch.owned.entry(owner).or_default().push(aspect);
            }
        }
        Ok(dispatch)
    }
}

impl super::Schema {
    pub(crate) fn index_dispatch(&self) -> &Arc<IndexDispatch> {
        &self.0.dispatch
    }

    pub(crate) fn index_slots(
        &self,
        aspect: SchemaAspectId,
    ) -> impl Iterator<Item = (usize, &IndexDecl)> {
        self.index_dispatch()
            .slots
            .get(&aspect)
            .into_iter()
            .flatten()
            .filter_map(|&at| self.indexes().get(at).map(|decl| (at, decl)))
    }

    /// Every probeable index affected by this aspect, including changes
    /// to a projection input or ownership alone.
    pub(crate) fn prefix_indexes(
        &self,
        source: SchemaAspectId,
    ) -> Option<&BTreeSet<SchemaAspectId>> {
        self.index_dispatch().prefix.get(&source)
    }

    // A deadline updates the measure without changing its scalar inputs.
    pub(crate) fn timed_groups(&self, aspect: SchemaAspectId) -> &[SchemaAspectId] {
        self.index_dispatch()
            .timed
            .get(&aspect)
            .map_or(&[], Vec::as_slice)
    }

    pub(crate) fn owned_indexes(&self, owner: SchemaAspectId) -> &[SchemaAspectId] {
        self.index_dispatch()
            .owned
            .get(&owner)
            .map_or(&[], Vec::as_slice)
    }

    pub(crate) fn index_owner(&self, aspect: SchemaAspectId) -> Option<SchemaAspectId> {
        self.0.index_owners.get(&aspect).copied()
    }

    /// Logical index definitions supplied by the program that owns these slots.
    pub fn named_index_binding(&self) -> Option<[u8; 32]> {
        self.0.named_index_binding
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

    /// Bind the program's named indexes, including those sharing a physical tree.
    pub fn named_index_binding(mut self, binding: [u8; 32]) -> Self {
        self.0.named_index_binding = Some(binding);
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
