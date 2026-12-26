//! Feed only changed sources to the prefix's persistent index roots.
//! Synthetic keys use the very same fixed-input producer as graph settlement.
use super::FieldReader;
use crate::indexes::{box_of, IndexImpact, IndexProbe, IndexQuery, IndexSet, IndexedChange};
use crate::rows::{Draft, RowKey, StoredCell};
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
        let Some(prefix) = &mut self.prefix else {
            return Err(Error::Schema("probe outside ordered evaluation"));
        };
        let schema = self.schema;
        let inputs = schema.aspect(aspect)?.index_sources();
        let derived = |id| schema.produces(id);
        if (inputs.is_empty() && derived(aspect)) || inputs.iter().copied().any(derived) {
            return Err(Error::Schema(
                "ordered edits precede settlement; probe derived fields in a producer",
            ));
        }
        self.rows.note_disclosure();
        let audience = Some(self.audience);
        let visible =
            super::probes::visibility(schema, audience, self.rows.base(), self.home.base(), aspect);
        let fence = Some((prefix.base, &mut *prefix.probes));
        let index = prefix.current;
        let found = index.tracked(schema, (aspect, owner), &query, fence, audience, visible)?;
        IndexSet::refine(schema, prefix.basis, aspect, &query, found)
    }
}

type Originals = BTreeMap<RowKey, Option<StoredCell>>;

fn originals<'a>(changes: impl Iterator<Item = &'a crate::rows::RowChange>) -> Originals {
    changes
        .map(|c| (c.key, c.before.as_ref().map(|a| a.cell().clone())))
        .collect()
}

fn at(key: RowKey, aspect: SchemaAspectId) -> RowKey {
    RowKey::new(key.scope(), key.cluster(), key.entity(), aspect)
}

impl IndexSet {
    /// A single candidate index root for all probes on this draft prefix.
    pub(crate) fn prefix(&self, schema: &Schema, rows: &mut Draft) -> Result<Self, Error> {
        let originals = originals(rows.changes()?.iter());
        let mut current = self.clone();
        current.advance_prefix(schema, rows, &originals)?;
        Ok(current)
    }

    pub(super) fn advance_stage<'a>(
        &mut self,
        schema: &Schema,
        rows: &crate::rows::RowSpace,
        changes: impl Iterator<Item = &'a crate::rows::RowChange>,
    ) -> Result<(), Error> {
        self.advance_prefix(schema, &mut Draft::new(rows.clone()), &originals(changes))
            .map(drop)
    }

    /// Advance from the opening head (or the preceding accepted stage).
    /// A deletion retires all keys. A rekey retires before installing.
    pub(super) fn advance_prefix(
        &mut self,
        schema: &Schema,
        rows: &mut Draft,
        originals: &Originals,
    ) -> Result<Vec<(Option<EntityId>, IndexImpact)>, Error> {
        let mut affected = BTreeSet::new();
        for decl in schema.indexes().iter().filter(|d| d.probeable()) {
            let aspect = decl.aspect();
            let inputs = schema.aspect(aspect)?.index_sources();
            for key in originals.keys().filter(|k| k.bundled()) {
                if (inputs.is_empty() && key.aspect() == aspect)
                    || inputs.contains(&key.aspect())
                    || schema.index_owner(aspect) == Some(key.aspect())
                {
                    affected.insert(at(*key, aspect));
                }
            }
        }
        // An index reads values, so a spilled field it watches is loaded here.
        let pages = rows.base().pages().clone();
        let values = |c: &Option<StoredCell>| c.as_ref().map(|v| v.materialize(&pages)).transpose();
        let (mut exact, mut edits) = (Vec::new(), Vec::new());
        for key in affected {
            let (aspect, entity) = (key.aspect(), key.entity());
            let decl = schema.aspect(aspect)?;
            let inputs = decl.index_sources();
            let mut pair = |aspect| -> Result<_, Error> {
                let k = at(key, aspect);
                let now = rows.get(&k)?;
                Ok([originals.get(&k).unwrap_or(&now).clone(), now])
            };
            let [mut before, mut after] = if inputs.is_empty() {
                pair(aspect)?
            } else {
                let (mut prior, mut next) = (Vec::new(), Vec::new());
                for &source in inputs {
                    let [old, new] = pair(source)?;
                    prior.push(old);
                    next.push(new);
                }
                let fixed = schema.producer(aspect).and_then(|(_, d)| d.fixed.as_ref());
                let project = fixed.ok_or(Error::Schema("missing index projection"))?;
                let image = |cells: Vec<Option<StoredCell>>| {
                    let fields = cells.iter().map(values).collect::<Result<Vec<_>, _>>()?;
                    let fields = fields.iter().map(|c| c.as_deref()).collect::<Vec<_>>();
                    match project(entity, &fields).map_err(Error::Producer)? {
                        DerivedOutput::Inline(values) => StoredCell::from_values(values).map(Some),
                        DerivedOutput::Absent => Ok(None),
                    }
                };
                [image(prior)?, image(next)?]
            };
            let owners = match schema.index_owner(aspect) {
                Some(owner) => pair(owner)?.map(|c| c.as_ref().and_then(crate::rows::named)),
                None => [None; 2],
            };
            if let (Some(_), [source, ..]) = (decl.spatial_bounds(), inputs) {
                let [prior, now] = &pair(*source)?;
                // A v14 projection may still be posted under its integer key.
                // Earlier stages can already have replaced it in this prefix.
                let stored = originals
                    .get(&key)
                    .map_or_else(|| rows.peek(&key), |c| Ok(c.clone()))?;
                if stored != before
                    && let Some(fields) = values(&stored)?
                    && self.posted(schema, key, &fields)?
                {
                    // Reparenting alone leaves the persisted projection untouched.
                    let rewritten = |&id| originals.contains_key(&at(key, id));
                    if !inputs.iter().any(rewritten) {
                        after = stored.clone();
                    }
                    before = stored;
                }
                if prior != now || before != after || owners[0] != owners[1] {
                    for ((owner, image), grid) in
                        owners.into_iter().zip([prior, now]).zip([&before, &after])
                    {
                        if let Some(grid) = grid
                            && let Some(area) = box_of(decl, values(image)?.as_deref())?
                        {
                            let prefix = grid.field(6).and_then(worth_value::Value::ordered_key);
                            let prefix = prefix.unwrap_or_default();
                            exact.push((owner, IndexImpact::Bounds(aspect, entity, area, prefix)));
                        }
                    }
                }
            }
            if before != after || owners[0] != owners[1] {
                edits.push((key, values(&before)?, values(&after)?, owners));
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
        self.apply(schema, &changes, IndexDecl::probeable)?;
        exact.extend(self.impacts(schema, &changes)?);
        Ok(exact)
    }
}
