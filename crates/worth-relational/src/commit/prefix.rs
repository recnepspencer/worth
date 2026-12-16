//! Feed only changed sources to the prefix's persistent index roots.
//! Synthetic keys use the very same fixed-input producer as graph settlement.
use super::FieldReader;
use crate::indexes::box_of;
use crate::indexes::{IndexImpact, IndexProbe, IndexQuery, IndexSet, IndexedChange};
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
        let prefix = self
            .prefix
            .as_mut()
            .ok_or(Error::Schema("probe outside ordered evaluation"))?;
        let decl = self.schema.aspect(aspect)?;
        let derived = |id| self.schema.produces(id);
        if (decl.index_sources().is_empty() && derived(aspect))
            || decl.index_sources().iter().copied().any(derived)
        {
            return Err(Error::Schema(
                "ordered edits precede settlement; probe derived fields in a producer",
            ));
        }
        self.rows.note_disclosure();
        let audience = Some(self.audience);
        let mut visible = super::probes::visibility(
            self.schema,
            audience,
            self.rows.base(),
            self.home.base(),
            aspect,
        );
        if matches!(query, IndexQuery::Neighbor { .. }) {
            let (found, range) =
                prefix
                    .current
                    .nearest(self.schema, aspect, owner, &query, &mut visible)?;
            prefix.probes.push(prefix.base.gap(
                self.schema,
                aspect,
                owner,
                range,
                audience,
                visible,
            )?);
            return Ok(found);
        }
        let seen = super::probes::selection(
            prefix.base.answer(self.schema, &query, aspect, owner)?,
            &mut visible,
        )?;
        prefix.probes.push(IndexProbe::Selection {
            audience,
            owner,
            aspect,
            query: query.clone(),
            seen,
        });
        let found = super::probes::selection(
            prefix.current.answer(self.schema, &query, aspect, owner)?,
            visible,
        )?;
        let IndexQuery::Overlap(_, area) = query else {
            return Ok(found);
        };
        let [source] = decl.index_sources() else {
            return Err(Error::Schema("overlap requires a box source"));
        };
        // A grid false positive is not a row read by the evaluator. Fence
        // its source at publication but invalidate within the wave only
        // against the exact old and new bounds below.
        let mut hits = Vec::new();
        for id in found {
            let cell = prefix.basis.aspect_cell(id, *source)?;
            let bounds = box_of(decl, cell.as_deref())?
                .ok_or(Error::Corrupt("spatial index row lacks a box"))?;
            if crate::indexes::meets(&area, &bounds) {
                hits.push(id);
            }
        }
        Ok(hits)
    }
}

type Originals = BTreeMap<RowKey, Option<StoredCell>>;

impl IndexSet {
    pub(super) fn advance_stage<'a>(
        &mut self,
        schema: &Schema,
        rows: &crate::rows::RowSpace,
        changes: impl Iterator<Item = &'a crate::rows::RowChange>,
    ) -> Result<(), Error> {
        let originals = changes
            .map(|c| (c.key, c.before.as_ref().map(|a| a.cell().clone())))
            .collect();
        self.advance_prefix(schema, &mut Draft::new(rows.clone()), &originals)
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
        for decl in schema.indexes() {
            if !decl.probeable() {
                continue;
            }
            let aspect = decl.aspect();
            let inputs = schema.aspect(aspect)?.index_sources();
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
        // An index reads values, so a spilled field it watches is loaded here.
        let pages = rows.base().pages().clone();
        let values = |cell: &Option<StoredCell>| {
            let cell = cell.as_ref().map(|cell| cell.materialize(&pages));
            cell.transpose()
        };
        let mut exact = Vec::new();
        let mut edits = Vec::new();
        for key in affected {
            let inputs = schema.aspect(key.aspect())?.index_sources();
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
                    .producer(key.aspect())
                    .and_then(|(_, d)| d.fixed.as_ref())
                    .ok_or(Error::Schema("missing index projection"))?;
                let image = |cells: Vec<Option<StoredCell>>| {
                    let fields = cells.iter().map(values).collect::<Result<Vec<_>, _>>()?;
                    let fields = fields.iter().map(|c| c.as_deref()).collect::<Vec<_>>();
                    match project(key.entity(), &fields).map_err(Error::Producer)? {
                        DerivedOutput::Inline(values) => StoredCell::from_values(values).map(Some),
                        DerivedOutput::Absent => Ok(None),
                    }
                };
                (image(prior)?, image(next)?)
            };
            let mut owners = [None, None];
            if let Some(owner) = schema.index_owner(key.aspect()) {
                let k = RowKey::new(key.scope(), key.cluster(), key.entity(), owner);
                let current = rows.get(&k)?;
                owners = [originals.get(&k).unwrap_or(&current), &current]
                    .map(|c| c.as_ref().and_then(crate::rows::named));
            }
            let decl = schema.aspect(key.aspect())?;
            if decl.spatial_bounds().is_some()
                && let [source] = inputs
            {
                let k = RowKey::new(key.scope(), key.cluster(), key.entity(), *source);
                let now = rows.get(&k)?;
                let prior = originals.get(&k).unwrap_or(&now);
                if prior != &now || owners[0] != owners[1] {
                    for (owner, image) in owners.into_iter().zip([prior, &now]) {
                        let image = image.as_ref().and_then(StoredCell::inline);
                        if let Some(area) = box_of(decl, image)? {
                            exact.push((
                                owner,
                                IndexImpact::Bounds(key.aspect(), key.entity(), area),
                            ));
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
