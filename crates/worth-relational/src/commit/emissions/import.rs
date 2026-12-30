//! Resolve source identities by the exact writer, subject, table and key.
//! A pick may carry just a reference. Follow its reverse ownership point
//! and resolve ancestor slots first, scanning each target writer once.
use super::landing::Drafted;
use super::{groups, previous, Error, Local, Owned, Tx};
use crate::constraints::{preview_sees, Occupant};
use crate::kernel::{
    accepted_correspondence, classify_import, correspondence_step, fresh_correspondence,
    import_source, transport, Bridge, Correspondence, ImportLife, TransportDecision,
};
use crate::lifecycle::Transition;
use crate::naming::{
    held_by, holder_key, is_lineage_row, lineage_key, lineage_record, NameHolder, NameState,
};
use crate::rows::{
    directory_key, ownership, presence_key, source_record, Edge, EmissionSource, NameHolderRow,
    OwnershipRow, RowKey, RowRead, RowSpace, StoredCell, SystemCluster, PRESENCE,
};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

mod search;
use search::{Pair, Point, Search};
use worth_id::{CommitId, EntityId, SchemaAspectId};

#[derive(Clone, Default)]
pub struct Remap {
    pub(in crate::commit) source: Option<RowSpace>,
    pub(super) drafted: Drafted,
    pub(super) slots: BTreeMap<RowKey, Owned>,
    /// The slot of each row that has to make way for one in `slots`.
    superseded: Vec<RowKey>,
    /// What the source forked from.
    pub(super) bases: Vec<RowSpace>,
    pub(super) ids: BTreeMap<EntityId, EntityId>,
    /// Back from each target row that stands for another source row.
    origins: BTreeMap<EntityId, EntityId>,
    source_keys: BTreeMap<RowKey, RowKey>,
    hidden: BTreeSet<EntityId>,
    /// Incoming addresses which have a different, uncertified target life.
    /// Keep the original ids for the normal disclosure-aware withdrawal pass.
    pub(super) divergent: BTreeMap<EntityId, ImportLife>,
    /// Retained target lives whose occupied base the source withdrew.
    pub(super) withdrawn_on_source: BTreeSet<EntityId>,
}

impl Tx {
    pub fn imported_mut(&mut self) -> &mut Remap {
        &mut self.imported
    }

    pub fn draft_and_remap(&mut self) -> (&mut crate::rows::Draft, &Remap) {
        (&mut self.rows, &self.imported)
    }

    // The source half and its deletion both look absent at the old id on
    // the target. Delete both halves and let deletion settlement judge the name.
    pub fn replay_removals(
        &mut self,
        keys: &BTreeSet<RowKey>,
        base: &RowSpace,
        source: &RowSpace,
    ) -> Result<(), Error> {
        if self.imported.ids.is_empty() {
            return Ok(());
        }
        for edge in keys.iter().filter_map(Edge::from_out_row) {
            let local = self.imported.edge(edge);
            let [key, _] = edge.keys();
            let [out, _] = local.keys();
            if local != edge
                && source.get(&key)?.is_none()
                && let Some(before) = base.get(&key)?
                && self.rows.get(&out)?.as_ref() == Some(before.cell())
            {
                local.delete(&mut self.rows)?;
            }
        }
        Ok(())
    }

    pub fn import_slots(
        &mut self,
        keys: &BTreeSet<RowKey>,
        (bases, source): (&[RowSpace], &RowSpace),
        selected: Option<CommitId>,
    ) -> Result<(), Error> {
        if !self.schema.derived().iter().any(|d| d.keyed()) {
            return Ok(());
        }
        self.imported.source = Some(source.clone());
        self.imported.bases = bases.to_vec();
        self.imported.drafted = Drafted::read(keys, (self.rows.base(), source), &self.schema)?;
        let mut writers = BTreeMap::<RowKey, Owned>::new();
        let mut incoming = crate::rows::Draft::new(source.clone());
        let schema = self.schema.clone();
        // A group key may itself name an emitted region. Resolve those
        // slots and the owner before looking up the target address.
        let mut visiting = BTreeSet::new();
        for root in references(keys, source)? {
            let mut pending = vec![(root, None)];
            while let Some((id, resume)) = pending.pop() {
                let Some((key, slot, group, fields)) = resume else {
                    if self.imported.ids.contains_key(&id) || self.imported.is_hidden(id) {
                        continue;
                    }
                    if !preview_sees(self.previewer.as_ref(), id)? {
                        self.imported.hidden.insert(id);
                        continue;
                    }
                    let Some(output) = schema
                        .emitter(id.table())
                        .filter(|_| !schema.witnessed(id.table()))
                    else {
                        continue;
                    };
                    let Some((key, slot)) = source_slot(source, (id, output))? else {
                        continue;
                    };
                    if !visiting.insert(id) || visiting.len() > schema.derived().len() {
                        return Err(Error::Corrupt("cyclic emitted ownership"));
                    }
                    let group = schema
                        .producer(output)
                        .and_then(|(_, d)| d.occupancy.as_deref());
                    let fields = group
                        .map(|g| groups::source_key(source, g, id))
                        .transpose()?;
                    let dependencies = fields
                        .as_ref()
                        .into_iter()
                        .flat_map(|v| v.entities())
                        .collect::<Vec<_>>();
                    pending.push((id, Some((key, slot, group, fields))));
                    pending.push((key.entity(), None));
                    pending.extend(dependencies.into_iter().map(|target| (target, None)));
                    continue;
                };
                visiting.remove(&id);
                if self.imported.is_hidden(key.entity())
                    || fields
                        .as_ref()
                        .is_some_and(|v| v.entities().any(|e| self.imported.is_hidden(e)))
                {
                    self.imported.hidden.insert(id);
                    continue;
                }
                let writer = ownership(self.imported.id(key.entity()), key.aspect());
                let (local, held) = if let (Some(g), Some(mut fields)) = (group, fields) {
                    self.imported.fields(&mut fields);
                    let encoded = crate::schema::GroupInputs::encode(
                        &fields.materialize(source.pages())?.to_vec(),
                    )?;
                    let row = self.rows.get(&g.address(writer.entity(), &encoded))?;
                    let held = g.prior(row.as_ref(), &encoded)?.0;
                    ((id.table().get(), encoded), held)
                } else {
                    if let std::collections::btree_map::Entry::Vacant(e) = writers.entry(writer) {
                        e.insert(previous(self, writer)?);
                    }
                    let local = (id.table().get(), slot.key);
                    let mut held = writers
                        .get(&writer)
                        .and_then(|set| set.get(&local))
                        .copied();
                    if held.is_none() && schema.address(id.table()).is_some() {
                        let from = crate::constraints::occupant(&schema, &mut incoming, id)?
                            .ok_or(Error::Corrupt("missing source holder"))?;
                        held = crate::constraints::address_holder(
                            &schema,
                            &mut self.rows,
                            from.at,
                            from.owner,
                            id.table(),
                            &local.1,
                        )?;
                    }
                    (local, held)
                };
                self.import_slot((bases, source), writer, local, id, held)?;
            }
        }
        let mut inverse = BTreeSet::new();
        let mut history = Correspondences::new(
            &self.base.graph,
            self.base_head(),
            import_source(
                self.advancing.merge_source,
                selected,
                self.advancing.adopts.map(|(_, head)| head),
            ),
        );
        for (&child, &target) in &self.imported.ids {
            let unique = inverse.insert(target);
            if !unique {
                return Err(Error::Corrupt("non-injective emitted import"));
            }
            if child == target || self.schema.address(child.table()).is_none() {
                continue;
            }
            let original = crate::constraints::occupant(&self.schema, &mut incoming, child)?
                .ok_or(Error::Corrupt("missing imported holder"))?;
            let local = crate::constraints::occupant(&self.schema, &mut self.rows, target)?;
            let address = ImportAddress {
                schema: &self.schema,
                original: &original,
                target,
            };
            let claim = crate::kernel::Transport {
                claimed: address.holder(self.rows.base())? == Some(target),
                inverse: unique,
            };
            let eligible = crate::kernel::same_life(original.compare(local.as_ref()), Some(claim));
            let life = history.classify(&address, eligible)?;
            if transport(life, false) == TransportDecision::Ignore {
                self.imported.divergent.insert(child, life);
            }
        }
        self.imported.withdrawn_on_source = history.withdrawn_on_source;
        self.imported
            .ids
            .retain(|id, target| id != target && !self.imported.divergent.contains_key(id));
        let ids = self.imported.ids.iter();
        self.imported.origins = ids.map(|(&id, &target)| (target, id)).collect();
        Ok(())
    }

    fn import_slot(
        &mut self,
        (bases, source): (&[RowSpace], &RowSpace),
        writer: RowKey,
        local: Local,
        child: EntityId,
        held: Option<EntityId>,
    ) -> Result<(), Error> {
        let named = self.schema.disclosed_output(child.table());
        let name = source_name(source, child)?;
        if let Some(id) = held {
            if id != child && !preview_sees(self.previewer.as_ref(), id)? {
                self.imported.hidden.extend([child, id]);
                return Ok(());
            }
            if id == child || !named || held_by(&mut self.rows, NameHolder::Entity(id))? == name {
                self.imported.ids.insert(child, id);
                return Ok(());
            }
            let reverting = self.transition() == Transition::Revert;
            let slot = writer.with_item(id);
            if name.is_none()
                || !superseded(self.rows.base(), (bases, source), (slot, id), reverting)?
            {
                return Err(Error::Naming("divergent emitted names"));
            }
            self.imported.superseded.push(slot);
        }
        let mapped = match name {
            Some(name) if named => self.retired_entity(name)?.unwrap_or(child),
            _ => child,
        };
        if mapped.table() != child.table() {
            return Err(Error::Naming("divergent emitted names"));
        }
        self.imported
            .slots
            .entry(writer)
            .or_default()
            .insert(local, mapped);
        self.imported.ids.insert(child, mapped);
        Ok(())
    }

    /// Refuses a commit that leaves a superseded row in its slot. Only a
    /// writer that runs hands a slot over, and unchanged inputs wake none.
    pub(in crate::commit) fn require_handovers(&mut self) -> Result<(), Error> {
        for slot in &self.imported.superseded {
            if self.rows.contains(slot)? {
                return Err(Error::Naming("divergent emitted names"));
            }
        }
        Ok(())
    }
}

/// Reconstruct a previously accepted pairing from retained merge parents.
/// Each bridge needs independent births or a certificate for its own
/// parents, including all bases of that earlier reconciliation.
struct ImportAddress<'a> {
    schema: &'a crate::Schema,
    original: &'a Occupant,
    target: EntityId,
}

impl ImportAddress<'_> {
    fn holder(&self, rows: &RowSpace) -> Result<Option<EntityId>, Error> {
        let prior = self.original;
        let key = prior
            .key
            .as_ref()
            .ok_or(Error::Corrupt("missing source key"))?;
        crate::constraints::address_holder(
            self.schema,
            &mut crate::rows::Draft::new(rows.clone()),
            prior.at,
            prior.owner,
            prior.id.table(),
            key,
        )
    }
}

struct Correspondences<'a> {
    graph: &'a crate::git::CommitGraph,
    target: CommitId,
    source: Option<CommitId>,
    bases: BTreeMap<(CommitId, CommitId), Vec<CommitId>>,
    prior: BTreeMap<Vec<CommitId>, Arc<BTreeSet<EntityId>>>,
    withdrawn_on_source: BTreeSet<EntityId>,
    remaining: usize,
}

impl<'a> Correspondences<'a> {
    fn new(graph: &'a crate::git::CommitGraph, target: CommitId, source: Option<CommitId>) -> Self {
        Self {
            graph,
            target,
            source,
            bases: BTreeMap::new(),
            prior: BTreeMap::new(),
            withdrawn_on_source: BTreeSet::new(),
            remaining: graph.limits.history_visits,
        }
    }

    fn merge_bases(&mut self, left: CommitId, right: CommitId) -> Result<Vec<CommitId>, Error> {
        let entry = self.bases.entry((left.min(right), left.max(right)));
        let bases = match entry {
            std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::btree_map::Entry::Vacant(entry) => entry.insert(
                self.graph
                    .advance_with_budget(left, right, &mut self.remaining)?
                    .1,
            ),
        };
        Ok(bases.clone())
    }

    fn node(&mut self, id: CommitId) -> Result<Arc<crate::git::CommitNode>, Error> {
        self.remaining = self
            .remaining
            .checked_sub(1)
            .ok_or(worth_merge::Error::WalkBudgetExhausted)?;
        self.graph.get(id)
    }

    /// Directory writes record every placement since the empty root.
    /// A base set is sorted by CommitGraph. Cache its prior addressable
    /// IDs across all keys in this import, including holders since deleted.
    fn prior_placements(
        &mut self,
        schema: &crate::Schema,
        bases: Vec<CommitId>,
    ) -> Result<Arc<BTreeSet<EntityId>>, Error> {
        if let Some(prior) = self.prior.get(&bases) {
            return Ok(Arc::clone(prior));
        }
        let mut prior = BTreeSet::new();
        let mut seen: BTreeSet<_> = bases.iter().copied().collect();
        let mut pending = bases.to_vec();
        while let Some(id) = pending.pop() {
            let node = self.node(id)?;
            for write in node.writes.load()?.iter() {
                let entity = write.key.entity();
                if write.present
                    && write.key == directory_key(entity)
                    && schema.address(entity.table()).is_some()
                {
                    prior.insert(entity);
                }
            }
            pending.extend(node.parents.iter().copied().filter(|p| seen.insert(*p)));
        }
        let prior = Arc::new(prior);
        self.prior.insert(bases, Arc::clone(&prior));
        Ok(prior)
    }

    fn classify(
        &mut self,
        address: &ImportAddress<'_>,
        eligible: bool,
    ) -> Result<ImportLife, Error> {
        let evidence = match self.source {
            Some(from) if eligible => Some(self.compare(address, from)?),
            _ => None,
        };
        Ok(classify_import(eligible, evidence))
    }

    fn search(&mut self, address: &ImportAddress<'_>, pair: Pair) -> Result<Search, Error> {
        let ((left, _), (right, _)) = pair;
        let bases = self.merge_bases(left, right)?;
        let mut required = BTreeSet::new();
        let mut empty = Vec::new();
        for &id in &bases {
            if let Some(holder) = address.holder(&self.node(id)?.snapshot.rows)? {
                required.insert((id, holder));
            } else {
                empty.push(id);
            }
        }
        Ok(Search::new(
            pair,
            required,
            self.prior_placements(address.schema, empty)?,
            !bases.is_empty(),
        ))
    }

    fn compare(&mut self, address: &ImportAddress<'_>, from: CommitId) -> Result<Bridge, Error> {
        let heads = ((self.target, address.target), (from, address.original.id));
        let mut search = self.search(address, heads)?;
        // Only strictly older parents can suspend a search. Keep the
        // recursion off the native stack. Certificates are address-local.
        let mut suspended = Vec::new();
        let mut bridges = BTreeMap::new();
        loop {
            if let Some(decision) = search.decision() {
                if let Some((outer, pair)) = suspended.pop() {
                    bridges.insert(pair, decision);
                    search = outer;
                    continue;
                }
                // Only the outer comparison can withdraw a target posting.
                if matches!(decision, Bridge::Unrelated) && search.withdrawn_on_source() {
                    self.withdrawn_on_source.insert(address.target);
                }
                return Ok(decision);
            }
            if let Some(pair) = search.visit(&bridges, |id| self.parents(address, id))? {
                suspended.push((search, pair));
                search = self.search(address, pair)?;
            }
        }
    }

    fn parents(
        &mut self,
        address: &ImportAddress<'_>,
        id: CommitId,
    ) -> Result<(Option<Point>, Option<Point>), Error> {
        let node = self.node(id)?;
        let mut parent = |id: &CommitId| -> Result<_, Error> {
            let rows = &self.node(*id)?.snapshot.rows;
            Ok(address.holder(rows)?.map(|holder| (*id, holder)))
        };
        let first = node.parents.first().map(&mut parent).transpose()?.flatten();
        let second = node.parents.get(1).map(parent).transpose()?.flatten();
        Ok((first, second))
    }
}

/// A reused key is another occurrence only if the source retired the old
/// holder and the target still has that exact occurrence at every base. The
/// source of a revert may predate the holder instead, and the holder may
/// have been edited or restored since if it still stands in its slot.
fn superseded(
    mut target: &RowSpace,
    (bases, mut source): (&[RowSpace], &RowSpace),
    (slot, id): (RowKey, EntityId),
    reverting: bool,
) -> Result<bool, Error> {
    let Some(name) = source_name(target, id)? else {
        return Ok(false);
    };
    let retired = NameState::Retired {
        last_holder: NameHolder::Entity(id),
    };
    let left = match lineage_record(&mut source, name)? {
        Some(record) => record.state == retired,
        None => reverting,
    };
    if bases.is_empty() || !left {
        return Ok(false);
    }
    if reverting {
        let held = lineage_record(&mut target, name)?.map(|record| record.state);
        for mut base in bases {
            let stood = lineage_record(&mut base, name)?.map(|record| record.state);
            if stood != held || base.row(&slot)? != target.row(&slot)? {
                return Ok(false);
            }
        }
        return Ok(true);
    }
    let Some(place) = target.placement(id)? else {
        return Ok(false);
    };
    let presence = presence_key(place, id);
    for base in bases {
        for key in [
            slot,
            source_record(id),
            directory_key(id),
            lineage_key(name),
        ] {
            if base.get(&key)? != target.get(&key)? {
                return Ok(false);
            }
        }
        if base.bundle(&presence)? != target.bundle(&presence)? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn references(keys: &BTreeSet<RowKey>, source: &RowSpace) -> Result<BTreeSet<EntityId>, Error> {
    let mut refs = BTreeSet::new();
    for key in keys {
        if key.cluster() == SystemCluster::Emissions.id()
            && key.aspect() != PRESENCE
            && key.item() != crate::rows::NO_ITEM
        {
            refs.insert(key.item());
        } else if let Some(edge) = Edge::from_row_or_name(key) {
            refs.extend([edge.from, edge.to]);
        } else if (key.bundled() || is_lineage_row(key))
            && let Some(row) = source.get(key)?
        {
            refs.extend(row.cell().entities());
        }
    }
    Ok(refs)
}

/// The slot the source keeps `child` in, and what it says there.
pub(super) fn source_slot(
    source: &RowSpace,
    child: (EntityId, SchemaAspectId),
) -> Result<Option<(RowKey, OwnershipRow)>, Error> {
    slot_in(|key| source.row(key), child)
}

/// The slot of `child` among the rows `get` reads.
pub(super) fn slot_in(
    mut get: impl FnMut(&RowKey) -> Result<Option<StoredCell>, Error>,
    (child, output): (EntityId, SchemaAspectId),
) -> Result<Option<(RowKey, OwnershipRow)>, Error> {
    let Some(source) = get(&source_record(child))? else {
        return Ok(None);
    };
    let subject = EmissionSource::decode(&source)?.subject;
    let key = ownership(subject, output).with_item(child);
    let slot = get(&key)?.ok_or(Error::Corrupt("missing emitted owner"))?;
    Ok(Some((key, OwnershipRow::decode(&slot)?)))
}

pub(super) fn source_name(
    source: &RowSpace,
    id: EntityId,
) -> Result<Option<worth_value::PersistentNameId>, Error> {
    let key = holder_key(NameHolder::Entity(id)).ok_or(Error::Naming("missing holder key"))?;
    source
        .row(&key)?
        .map(|cell| NameHolderRow::decode(&cell).map(|row| row.name))
        .transpose()
}

impl Remap {
    pub(super) fn slot(&self, writer: RowKey, local: &Local) -> Option<EntityId> {
        self.slots.get(&writer)?.get(local).copied()
    }

    /// Whether the source split or merged names away.
    pub(in crate::commit) fn consumes(&self) -> bool {
        self.drafted.pools().next().is_some()
    }

    pub fn is_hidden(&self, id: EntityId) -> bool {
        self.hidden.contains(&id)
    }

    pub fn source_absent(&self, source: &RowSpace, key: &RowKey) -> Result<bool, Error> {
        let original = self.source_keys.get(key).unwrap_or(key);
        Ok(source.get(original)?.is_none())
    }

    pub(super) fn id(&self, id: EntityId) -> EntityId {
        self.ids.get(&id).copied().unwrap_or(id)
    }

    /// The source row that `target` stands for. A row the source also has, but
    /// lands on another one, stands for none.
    pub(super) fn origin(&self, target: EntityId) -> Option<EntityId> {
        let itself = (!self.ids.contains_key(&target)).then_some(target);
        self.origins.get(&target).copied().or(itself)
    }

    pub fn edge(&self, edge: Edge) -> Edge {
        Edge {
            from: self.id(edge.from),
            to: self.id(edge.to),
            ..edge
        }
    }

    pub fn fields(&self, cell: &mut StoredCell) {
        if !self.ids.is_empty() {
            *cell = cell.renamed(|id| self.id(id));
        }
    }

    pub fn endpoints(
        &mut self,
        schema: &crate::Schema,
        writes: &mut Vec<(RowKey, Option<StoredCell>)>,
    ) -> Result<(), Error> {
        if !self.hidden.is_empty() {
            writes.retain(|(key, cell)| {
                if let Some(edge) = Edge::from_row_or_name(key) {
                    // An authored disclosure edge moves with the child's
                    // placement. Suppressing its removal leaves a spurious
                    // modify/delete conflict on a hidden owner. Producer
                    // edges have already been excluded from authored intent.
                    if cell.is_none()
                        && Edge::from_row(key).is_some()
                        && schema
                            .classes()
                            .child(edge.from.table())
                            .is_some_and(|c| c.via == edge.kind)
                    {
                        return true;
                    }
                    return !self.is_hidden(edge.from) && !self.is_hidden(edge.to);
                }
                !is_lineage_row(key)
                    || !cell
                        .iter()
                        .flat_map(StoredCell::entities)
                        .any(|id| self.hidden.contains(&id))
            });
        }
        if self.ids.is_empty() {
            return Ok(());
        }
        for (key, cell) in writes {
            if let Some(edge) = Edge::from_row(key) {
                let [out, back] = self.edge(edge).keys();
                let local = if Edge::from_out_row(key).is_some() {
                    out
                } else {
                    back
                };
                if self.source_keys.insert(local, *key).is_some() {
                    return Err(Error::Schema("ambiguous merged endpoint"));
                }
                *key = local;
            } else if (key.bundled() || is_lineage_row(key))
                && let Some(cell) = cell
            {
                self.fields(cell);
            }
        }
        Ok(())
    }
}
