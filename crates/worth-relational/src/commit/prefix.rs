//! Feed only changed sources to the prefix's persistent index roots.
//! Synthetic keys use the very same fixed-input producer as graph settlement.
use super::FieldReader;
use crate::indexes::{box_of, stage_crossings, IndexProbe, IndexQuery, IndexSet, IndexedChange};
use crate::regions::{Lane, RowCrossing};
use crate::rows::{aspect_key, Draft, RowKey, StoredCell};
use crate::schema::{DerivedOutput, IndexDecl, Schema};
use crate::Error;
use std::collections::{BTreeMap, BTreeSet};
use worth_authz::Audience;
use worth_id::{EntityId, SchemaAspectId};
use worth_value::KeyRange;

pub(super) struct PrefixReader<'a> {
    /// The opening rows an evaluation over an accepted prefix reads.
    /// An ordinary draft has none: its probes answer from its opening head.
    pub(super) basis: Option<&'a mut Draft>,
    pub(super) base: &'a IndexSet,
    pub(super) current: &'a IndexSet,
    pub(super) probes: &'a mut Vec<IndexProbe>,
}

impl<'a> FieldReader<'a> {
    /// Index candidates in entity order. Record the opening answer for
    /// publication separately from what the accepted prefix answers. An
    /// ordinary draft has no prefix: it is answered by the head it began
    /// on, without its own writes, and an overlap's candidates are those of
    /// the grid, for the caller to test against the boxes it reads.
    pub fn probe(
        &mut self,
        aspect: SchemaAspectId,
        query: IndexQuery,
        owner: Option<EntityId>,
    ) -> Result<Vec<EntityId>, Error> {
        let (audience, visible) = self.probing(aspect)?;
        let schema = self.schema;
        let prefix = self.prefix.as_mut().ok_or(UNPROBED)?;
        let fence = Some((prefix.base, &mut *prefix.probes));
        let index = prefix.current;
        let found = index.tracked(
            schema,
            Lane::of(aspect, owner),
            &query,
            fence,
            audience,
            visible,
        )?;
        match &mut prefix.basis {
            Some(basis) => IndexSet::refine(schema, basis, aspect, &query, found),
            None => Ok(found),
        }
    }

    /// The visible rows an ordered index lists in `range`, in its order, on
    /// the head this attempt began on. A commit that changes which rows
    /// those are, or under which keys, refuses this attempt at the fence.
    pub fn list(
        &mut self,
        aspect: SchemaAspectId,
        range: KeyRange,
    ) -> Result<Vec<EntityId>, Error> {
        let (audience, visible) = self.probing(aspect)?;
        let prefix = self.prefix.as_mut().ok_or(UNPROBED)?;
        let lane = Lane::Global(aspect);
        let probe = (prefix.base).gap(self.schema, lane, range, audience, visible)?;
        let listed = match &probe {
            IndexProbe::Gap { seen, .. } => seen.iter().map(|(_, id)| *id).collect(),
            IndexProbe::Selection { .. }
            | IndexProbe::Producer { .. }
            | IndexProbe::Group { .. } => Vec::new(),
        };
        prefix.probes.push(probe);
        Ok(listed)
    }

    /// Who a probe of `aspect` answers to and which rows they see, once
    /// its index is one this draft may ask before settling.
    fn probing(
        &mut self,
        aspect: SchemaAspectId,
    ) -> Result<
        (
            Option<Audience>,
            impl FnMut(EntityId) -> Result<bool, Error> + use<'a>,
        ),
        Error,
    > {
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
        Ok((audience, visible))
    }

    /// Reads `aspects` of each of `rows` as the head this attempt began on
    /// holds them: whether the audience sees the row and each aspect, and
    /// the cells it sees. A commit changing any refuses this attempt.
    pub fn observe(&mut self, rows: &[EntityId], aspects: &[SchemaAspectId]) -> Result<(), Error> {
        for &entity in rows {
            let Some(shown) = self.disclosed_aspects(entity, aspects)? else {
                continue;
            };
            let Some(at) = self.committed_at(entity)? else {
                continue;
            };
            for (&aspect, shown) in aspects.iter().zip(shown) {
                if shown {
                    self.rows.get_committed(&aspect_key(at, entity, aspect))?;
                }
            }
        }
        Ok(())
    }
}

const UNPROBED: Error = Error::Schema("this reader answers no index probe");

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
    /// Answers both images of every row the stage moved.
    pub(super) fn advance_prefix(
        &mut self,
        schema: &Schema,
        rows: &mut Draft,
        originals: &Originals,
    ) -> Result<Vec<RowCrossing>, Error> {
        let mut affected = BTreeSet::new();
        for decl in schema.indexes().iter().filter(|d| d.probeable()) {
            let aspect = decl.aspect();
            let inputs = schema.aspect(aspect)?.index_sources();
            for key in originals.keys().filter(|k| k.bundled()) {
                if key.aspect() == aspect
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
        let (mut crossings, mut edits) = (Vec::new(), Vec::new());
        for key in affected {
            let (aspect, entity) = (key.aspect(), key.entity());
            let decl = schema.aspect(aspect)?;
            let inputs = decl.index_sources();
            let mut pair = |aspect| -> Result<_, Error> {
                let k = at(key, aspect);
                let now = rows.get(&k)?;
                Ok([originals.get(&k).unwrap_or(&now).clone(), now])
            };
            let [before, after] = if inputs.is_empty() {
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
            let mut boxes = [None; 2];
            if let (Some(_), [source, ..]) = (decl.spatial_bounds(), inputs) {
                for (area, image) in boxes.iter_mut().zip(&pair(*source)?) {
                    *area = box_of(decl, values(image)?.as_deref())?;
                }
            }
            let (before_values, after_values) = (values(&before)?, values(&after)?);
            let change = IndexedChange {
                owners,
                key: &key,
                before: before_values.as_deref(),
                after: after_values.as_deref(),
                text_scope: None,
            };
            stage_crossings(schema, &change, boxes, &pages, &mut crossings)?;
            if before != after || owners[0] != owners[1] {
                edits.push((key, before_values, after_values, owners));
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
        Ok(crossings)
    }
}
