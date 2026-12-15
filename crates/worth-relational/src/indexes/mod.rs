//! Every index a branch head keeps, one slot per declared index, each fed
//! incrementally by row changes so it is queryable on an uncommitted
//! candidate as well as on a committed head.

mod arena;
mod corpus;
mod group;
mod interval;
mod inverse;
mod multikey;
mod neighbor;
mod ordered;
mod partitions;
mod probe;
pub(crate) use probe::meets;
mod probes;
mod settlement;
mod spatial;
pub(crate) use settlement::{box_of, corners, field, rank_of, Extent, Watch};
mod text;
mod wire;

use std::collections::BTreeSet;
use std::sync::Arc;

use worth_authz::FieldPolicy;
use worth_id::ScopeKey;
use worth_value::Value;

pub use crate::schema::IndexQuery;
pub use arena::Arena;
pub(crate) use corpus::corpus_error;
pub(crate) use group::{Contribution, GroupEdit};
pub use inverse::InversePredicates;
pub(crate) use probe::{IndexImpact, IndexProbe, Wanted};
pub use probes::KeyProbe;
pub(crate) use spatial::aabb_of;
pub(crate) use wire::SlotWire;
pub(crate) use worth_value::KeyRange;

use crate::pages::Pages;
use crate::rows::{RowKey, Scope, RESERVED_CLUSTERS};
use crate::schema::{Blobs, ExtractInput, IndexDecl, Schema, Staged};
use crate::Error;
use arena::DenseArena;
use group::GroupSlot;
pub(crate) use interval::interval_of;
use interval::IntervalSlot;
use multikey::{keys_of, MultikeySlot};
use ordered::OrderedIndex;
use spatial::GridIndex;
use text::TextIndex;

#[derive(Clone)]
enum IndexSlot {
    GroupSum(GroupSlot),
    Ordered(OrderedIndex),
    Spatial(GridIndex),
    Text(TextIndex),
    Arena(DenseArena),
    Interval(IntervalSlot),
    Multikey(MultikeySlot),
}

/// One row change as an index sees it.
#[derive(Clone, Copy)]
pub(crate) struct IndexedChange<'a> {
    pub(crate) owners: [Option<worth_id::EntityId>; 2],
    pub(crate) key: &'a RowKey,
    pub(crate) before: Option<&'a [Value]>,
    pub(crate) after: Option<&'a [Value]>,
    /// Only text postings use a placement as part of their index state.
    pub(crate) text_scope: Option<ScopeKey>,
}

#[derive(Clone)]
pub struct IndexSet {
    slots: Arc<Vec<IndexSlot>>,
    partitions: partitions::Partitions,
    pages: Pages,
}

impl IndexSet {
    pub(crate) fn new(schema: &Schema, pages: &Pages) -> Result<Self, Error> {
        let slots = schema
            .indexes()
            .iter()
            .enumerate()
            .map(|(position, decl)| Self::empty_slot(schema, pages, position, decl))
            .collect::<Result<_, Error>>()?;
        Ok(Self {
            slots: Arc::new(slots),
            partitions: worth_ptree::PTree::new(crate::pages::PagedTreeStore::over(pages)),
            pages: pages.clone(),
        })
    }

    /// The pages this head's indexes live on.
    pub(crate) fn pages(&self) -> &Pages {
        &self.pages
    }

    /// The values `fields` yield for the multikey or text index `decl`:
    /// what its aspect's extractor answers, reading blobs from `blobs`, or
    /// else its fields as stored.
    pub(crate) fn row_keys(
        schema: &Schema,
        decl: &IndexDecl,
        fields: &[Value],
        blobs: Blobs<'_>,
    ) -> Result<Vec<Value>, Error> {
        if let Some(extractor) = schema.extractor(decl.aspect()) {
            return extractor.extract(&ExtractInput::new(fields, blobs));
        }
        Ok(match *decl {
            IndexDecl::Text { field, .. } => fields.get(field).cloned().into_iter().collect(),
            IndexDecl::GroupSum { .. }
            | IndexDecl::Ordered { .. }
            | IndexDecl::Spatial { .. }
            | IndexDecl::Arena { .. }
            | IndexDecl::Interval { .. }
            | IndexDecl::Multikey { .. } => fields.to_vec(),
        })
    }

    /// Whether any declared index reads rows of `key`.
    pub(crate) fn watches(schema: &Schema, key: &RowKey) -> bool {
        key.scope() == Scope::Branch
            && key.cluster() < RESERVED_CLUSTERS
            && schema
                .indexes()
                .iter()
                .any(|decl| decl.aspect() == key.aspect())
    }

    /// Cold slots are positional. A partial zip or an absent probe would
    /// silently turn a damaged snapshot into a plausible incomplete answer.
    pub fn check_slots(&self, schema: &Schema) -> Result<(), Error> {
        if schema.indexes().len() != self.slots.len() {
            return Err(Error::Corrupt("index slot count"));
        }
        for (position, (decl, slot)) in schema.indexes().iter().zip(self.slots.iter()).enumerate() {
            match (decl, slot) {
                (IndexDecl::GroupSum { aspect, unit, .. }, IndexSlot::GroupSum(index))
                    if index.binding == GroupSlot::binding(schema, position, *aspect, unit)? => {}
                (IndexDecl::Ordered { .. }, IndexSlot::Ordered(_))
                | (IndexDecl::Spatial { .. }, IndexSlot::Spatial(_))
                | (IndexDecl::Arena { .. }, IndexSlot::Arena(_))
                | (IndexDecl::Interval { .. }, IndexSlot::Interval(_))
                | (IndexDecl::Multikey { .. }, IndexSlot::Multikey(_)) => {}
                (IndexDecl::Text { aspect, field }, IndexSlot::Text(index))
                    if *field == index.field
                        && text_policy(schema, *aspect, *field)? == index.policy => {}
                _ => return Err(Error::Corrupt("index slot does not match its declaration")),
            }
        }
        Ok(())
    }

    /// Feeds one batch of watched row changes to every index of their
    /// aspect that `include` names; each index applies its share as one
    /// batch, an extractor reading the blobs the commit `staged` ahead of
    /// the store.
    pub(crate) fn apply(
        &mut self,
        schema: &Schema,
        changes: &[IndexedChange<'_>],
        include: impl Fn(&IndexDecl) -> bool,
        staged: &Staged,
    ) -> Result<(), Error> {
        self.check_slots(schema)?;
        if changes.is_empty() {
            return Ok(());
        }
        let blobs = Blobs::stored(&self.pages).staged(staged);
        let slots = Arc::make_mut(&mut self.slots);
        for (decl, slot) in schema.indexes().iter().zip(slots.iter_mut()) {
            // A text index may share an ordered field. Its disclosure
            // scopes are fed only from complete committed row images.
            if include(decl) {
                Self::feed_slot(blobs, schema, changes, decl, slot)?;
            }
        }
        self.apply_partitions(schema, changes, staged)
    }

    fn empty_slot(
        schema: &Schema,
        pages: &Pages,
        position: usize,
        decl: &IndexDecl,
    ) -> Result<IndexSlot, Error> {
        Ok(match *decl {
            IndexDecl::GroupSum { aspect, unit, .. } => IndexSlot::GroupSum(GroupSlot::new(
                GroupSlot::binding(schema, position, aspect, unit)?,
                pages,
            )),
            IndexDecl::Ordered { .. } => IndexSlot::Ordered(OrderedIndex::new(pages)),
            IndexDecl::Spatial { .. } => IndexSlot::Spatial(GridIndex::new(pages)),
            IndexDecl::Text { aspect, field } => {
                let policy = text_policy(schema, aspect, field)?;
                IndexSlot::Text(TextIndex::new(field, policy, pages)?)
            }
            IndexDecl::Arena { .. } => IndexSlot::Arena(DenseArena::new(pages)),
            IndexDecl::Interval { .. } => IndexSlot::Interval(IntervalSlot::new(pages)),
            IndexDecl::Multikey { .. } => IndexSlot::Multikey(MultikeySlot::new(pages)),
        })
    }

    fn feed_slot(
        blobs: Blobs<'_>,
        schema: &Schema,
        changes: &[IndexedChange<'_>],
        decl: &IndexDecl,
        slot: &mut IndexSlot,
    ) -> Result<(), Error> {
        let keys = |fields: Option<&[Value]>, decl: &IndexDecl| {
            fields
                .map(|fields| Self::row_keys(schema, decl, fields, blobs))
                .transpose()
        };
        let mine = || {
            changes
                .iter()
                .filter(|change| change.key.aspect() == decl.aspect())
        };
        match (decl, slot) {
            (IndexDecl::GroupSum { .. }, IndexSlot::GroupSum(index)) => index.update(mine())?,
            (IndexDecl::Ordered { field, .. }, IndexSlot::Ordered(index)) => {
                index.update(mine().map(|change| {
                    (
                        change.key.entity(),
                        change.before.and_then(|fields| fields.get(*field)),
                        change.after.and_then(|fields| fields.get(*field)),
                    )
                }))?
            }
            (IndexDecl::Spatial { .. }, IndexSlot::Spatial(index)) => index
                .update(mine().map(|change| (change.key.entity(), change.before, change.after)))?,
            (IndexDecl::Text { .. }, IndexSlot::Text(index)) => {
                index.update(mine(), |fields| keys(fields, decl))?;
            }
            (IndexDecl::Interval { low, high, .. }, IndexSlot::Interval(index)) => {
                let of = |fields: &[Value]| interval_of(fields, *low, *high);
                index.update(mine().map(|change| {
                    (
                        change.key.entity(),
                        change.before.and_then(of),
                        change.after.and_then(of),
                    )
                }))?;
            }
            (IndexDecl::Multikey { .. }, IndexSlot::Multikey(index)) => {
                let of = |fields| -> Result<BTreeSet<Vec<u8>>, Error> {
                    Ok(keys(fields, decl)?
                        .map(|values| keys_of(&values))
                        .unwrap_or_default())
                };
                let mut postings = Vec::new();
                for change in mine() {
                    postings.push((change.key.entity(), of(change.before)?, of(change.after)?));
                }
                index.update(postings)?;
            }
            (IndexDecl::Arena { .. }, IndexSlot::Arena(index)) => index.update(
                mine().map(|change| (change.key.cluster(), change.key.entity(), change.after)),
            )?,
            _ => return Err(Error::Schema("index slot does not match its declaration")),
        }
        Ok(())
    }
}

/// How the text an index tokenizes is disclosed: its field's policy, or,
/// for text an extractor draws from the whole row, the strictest policy of
/// any field. Neither a sealed secret field nor a capability field can feed
/// a text index: a persisted text index records only whether it is
/// sensitive, so it could not carry the capability its postings need.
pub fn text_policy(
    schema: &Schema,
    aspect: worth_id::SchemaAspectId,
    field: usize,
) -> Result<FieldPolicy, Error> {
    let decl = schema.aspect(aspect)?;
    let policies = decl.policies();
    let fields = match schema.extractor(aspect) {
        Some(_) => 0..decl.width(),
        None => field..field + 1,
    };
    let mut policy = FieldPolicy::Open;
    for field in fields {
        match policies.get(field).ok_or(Error::Schema("text field"))? {
            FieldPolicy::Open => {}
            FieldPolicy::Sensitive => policy = FieldPolicy::Sensitive,
            FieldPolicy::Capability(_) => {
                return Err(Error::Schema(
                    "a capability field cannot feed a text index; index an open or sensitive field",
                ))
            }
            FieldPolicy::Secret => return Err(worth_authz::Error::SecretFieldNotIndexable.into()),
        }
    }
    Ok(policy)
}
