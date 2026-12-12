//! Feed only changed sources to the prefix's persistent index roots.
//! Synthetic keys use the very same fixed-input producer as graph settlement.
use super::FieldReader;
use crate::indexes::{IndexImpact, IndexProbe, IndexQuery, IndexSet, IndexedChange};
use crate::rows::{cell, Cell, Draft, RowKey};
use crate::schema::{DerivedOutput, IndexDecl, Schema};
use crate::Error;
use std::collections::{BTreeMap, BTreeSet};
use worth_id::{EntityId, SchemaAspectId};

pub(super) struct PrefixReader<'a> {
    pub(super) basis: &'a mut Draft,
    pub(super) base: &'a IndexSet,
    pub(super) current: &'a IndexSet,
    pub(super) probes: &'a mut Vec<IndexProbe>,
}

impl FieldReader<'_> {
    /// Index candidates in entity order. Record the opening answer for
    /// publication separately from what the accepted prefix answers.
    pub fn probe(
        &mut self,
        aspect: SchemaAspectId,
        query: IndexQuery,
        owner: Option<EntityId>,
    ) -> Result<Vec<EntityId>, Error> {
        let prefix = self
            .prefix
            .as_mut()
            .ok_or(Error::Schema("probe outside ordered evaluation"))?;
        let seen = query.answer(self.schema, prefix.base, aspect, owner)?;
        prefix.probes.push(IndexProbe::Selection {
            owner,
            aspect,
            query: query.clone(),
            seen,
        });
        query.answer(self.schema, prefix.current, aspect, owner)
    }
}

type Originals = BTreeMap<RowKey, Option<Cell>>;

impl IndexSet {
    /// Advance from the opening head (or the preceding accepted stage).
    /// A deletion retires all keys. A rekey retires before installing.
    pub(super) fn advance_prefix(
        &mut self,
        schema: &Schema,
        rows: &mut Draft,
        originals: &Originals,
    ) -> Result<Vec<(Option<EntityId>, IndexImpact)>, Error> {
        let mut affected = BTreeSet::new();
        for decl in schema.indexes() {
            if !matches!(
                decl,
                IndexDecl::Multikey { .. } | IndexDecl::Interval { .. } | IndexDecl::Spatial { .. }
            ) {
                continue;
            }
            let aspect = decl.aspect();
            let inputs = &schema.aspect(aspect)?.index_sources;
            for key in originals.keys().filter(|k| k.bundled()) {
                if (inputs.is_empty() && key.aspect() == aspect)
                    || inputs.contains(&key.aspect())
                    || schema.index_owner(aspect) == Some(key.aspect())
                {
                    affected.insert(RowKey::new(
                        key.scope(),
                        key.cluster(),
                        key.entity(),
                        aspect,
                    ));
                }
            }
        }
        let mut edits = Vec::new();
        for key in affected {
            let inputs = &schema.aspect(key.aspect())?.index_sources;
            let (before, after) = if inputs.is_empty() {
                let value = rows.get(&key)?;
                (originals.get(&key).unwrap_or(&value).clone(), value)
            } else {
                let mut prior = Vec::new();
                let mut next = Vec::new();
                for &source in inputs {
                    let input = RowKey::new(key.scope(), key.cluster(), key.entity(), source);
                    // An unchanged companion bound can still decide a hit.
                    let value = rows.get(&input)?;
                    prior.push(originals.get(&input).unwrap_or(&value).clone());
                    next.push(value);
                }
                let project = schema
                    .derived()
                    .iter()
                    .find(|d| d.output() == key.aspect())
                    .and_then(|d| d.fixed.as_ref())
                    .ok_or(Error::Schema("missing index projection"))?;
                let image = |cells: Vec<Option<Cell>>| {
                    let fields = cells.iter().map(|c| c.as_deref()).collect::<Vec<_>>();
                    match project(key.entity(), &fields).map_err(Error::Producer)? {
                        DerivedOutput::Inline(values) => Ok(Some(cell(values))),
                        DerivedOutput::Absent => Ok(None),
                        DerivedOutput::Blob(_) => {
                            Err(Error::Schema("inline index projection required"))
                        }
                    }
                };
                (image(prior)?, image(next)?)
            };
            let mut owners = [None, None];
            if let Some(owner) = schema.index_owner(key.aspect()) {
                let k = RowKey::new(key.scope(), key.cluster(), key.entity(), owner);
                let current = rows.get(&k)?;
                owners = [originals.get(&k).unwrap_or(&current), &current]
                    .map(|c| c.as_deref().and_then(crate::rows::named));
            }
            if before != after || owners[0] != owners[1] {
                edits.push((key, before, after, owners));
            }
        }
        let mut changes: Vec<_> = edits
            .iter()
            .map(|(key, before, after, owners)| IndexedChange {
                owners: *owners,
                key,
                before: before.as_deref(),
                after: after.as_deref(),
                text_scope: None,
            })
            .collect();
        changes.sort_by_key(|change| change.after.is_some());
        self.apply(schema, &changes)?;
        self.impacts(schema, &changes)
    }
}
