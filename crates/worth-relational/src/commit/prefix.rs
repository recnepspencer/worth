//! Feed only changed sources to the prefix's persistent index roots.
//! Synthetic keys use the very same fixed-input producer as graph settlement.
use super::feed::{aspect_at, materialize_opt, IndexChanges, MaterializedChange};
use super::FieldReader;
use crate::indexes::{index_images, stage_crossings, IndexProbe, IndexQuery, IndexSet};
use crate::regions::{Lane, RowCrossing};
use crate::rows::{aspect_key, Draft, RowKey, StoredCell};
use crate::schema::{IndexDecl, Schema};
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

impl IndexSet {
    /// A single candidate index root for all probes on this draft prefix.
    pub(crate) fn prefix(&self, schema: &Schema, rows: &mut Draft) -> Result<Self, Error> {
        let originals = originals(rows.changes()?.iter());
        let mut current = self.clone();
        current.advance_prefix(schema, rows, &originals, None)?;
        Ok(current)
    }

    pub(super) fn advance_stage<'a>(
        &mut self,
        schema: &Schema,
        rows: &crate::rows::RowSpace,
        changes: impl Iterator<Item = &'a crate::rows::RowChange>,
    ) -> Result<(), Error> {
        self.advance_prefix(
            schema,
            &mut Draft::new(rows.clone()),
            &originals(changes),
            None,
        )
    }

    /// Advance from the opening head (or the preceding accepted stage).
    /// A deletion retires all keys. A rekey retires before installing.
    /// Only ordered edits need crossings to fence speculative readers.
    pub(super) fn advance_prefix(
        &mut self,
        schema: &Schema,
        rows: &mut Draft,
        originals: &Originals,
        mut crossings: Option<&mut Vec<RowCrossing>>,
    ) -> Result<(), Error> {
        let mut affected = BTreeSet::new();
        for key in originals.keys().filter(|key| key.bundled()) {
            affected.extend(
                schema
                    .timed_groups(key.aspect())
                    .iter()
                    .map(|&aspect| aspect_at(*key, aspect)),
            );
            if let Some(indexes) = schema.prefix_indexes(key.aspect()) {
                affected.extend(indexes.iter().map(|&aspect| aspect_at(*key, aspect)));
            }
        }
        // An index reads values, so a spilled field it watches is loaded here.
        let pages = rows.base().pages().clone();
        let mut batch = IndexChanges::default();
        for key in affected {
            let (aspect, entity) = (key.aspect(), key.entity());
            let decl = schema.aspect(aspect)?;
            let mut pair = |aspect| -> Result<_, Error> {
                let k = aspect_at(key, aspect);
                let now = rows.get(&k)?;
                Ok([originals.get(&k).unwrap_or(&now).clone(), now])
            };
            let [before, after] = index_images(schema, decl, entity, [&pages; 2], &mut pair)?;
            let owners = match schema.index_owner(aspect) {
                Some(owner) => pair(owner)?.map(|c| c.as_ref().and_then(crate::rows::named)),
                None => [None; 2],
            };
            let deadlines = if decl.group_slot().is_some()
                && let Some(&deadline) = schema.deadlines().get(&entity.table())
            {
                pair(deadline)?.map(|cell| cell.as_ref().and_then(super::feed::deadline))
            } else {
                [None; 2]
            };
            let entry = MaterializedChange {
                deadlines,
                key,
                owners,
                before: materialize_opt(&pages, before.cell.as_ref())?,
                after: materialize_opt(&pages, after.cell.as_ref())?,
                text_scope: None,
            };
            if let Some(into) = crossings.as_deref_mut() {
                stage_crossings(
                    schema,
                    &entry.as_indexed(),
                    [before.area, after.area],
                    &pages,
                    into,
                )?;
            }
            let [prior, next] = deadlines;
            if before.cell != after.cell || owners[0] != owners[1] || prior != next {
                batch.push(entry);
            }
        }
        batch.apply(self, schema, IndexDecl::probeable)
    }
}
