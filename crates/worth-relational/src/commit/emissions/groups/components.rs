//! Hydrate only the repair frontier from the branch's own postings. Plain
//! relations already have both half indexes. Two-ended rows need an opening
//! image and a posting under each end, including suppressed and fixed ends.
use super::{Delta, GroupInputs, Tx};
use crate::components::{ComponentEdit as Edit, ComponentLink, Components, Load};
use crate::kernel::link_endpoint;
use crate::rows::{cell, locate, out_key, sources, targets, Draft, RowKey, SystemCluster};
use crate::schema::{ComponentInputs, LinkInputs};
use crate::{Error, RelationEdge};
use std::collections::{BTreeMap, BTreeSet};
use worth_id::{EntityId, SchemaAspectId};
use worth_value::{GraphBreach, Value};

struct Frontier<'a> {
    group: &'a GroupInputs,
    inputs: &'a ComponentInputs,
    rows: &'a mut Draft,
}

// Nested class children may share a root cluster. Connectivity is
// partitioned by the immediate owner named in the declaration.
fn owner(rows: &mut Draft, id: EntityId, via: SchemaAspectId) -> Result<EntityId, Error> {
    match rows.aspect_cell(id, via)?.as_deref() {
        Some([Value::Entity(owner)]) => Ok(*owner),
        _ => Err(Error::Schema("missing component owner")),
    }
}

fn flag(
    rows: &mut Draft,
    id: EntityId,
    field: Option<SchemaAspectId>,
    default: bool,
) -> Result<bool, Error> {
    let Some(field) = field else {
        return Ok(default);
    };
    match rows.aspect_cell(id, field)?.as_deref() {
        Some([Value::Bool(b)]) => Ok(*b),
        _ => Err(Error::Schema("missing component flag")),
    }
}

impl Frontier<'_> {
    fn posting(&self, id: EntityId) -> RowKey {
        RowKey::system(SystemCluster::Groups, id, self.group.key)
    }

    fn restore(&mut self, graph: &mut Components, id: EntityId) -> Result<(), Error> {
        if graph.label(id).is_none()
            && let Some(row) = self.rows.get(&self.group.reverse(id))?
        {
            graph.restore(id, self.group.component_address(&row)?.1);
        }
        Ok(())
    }

    fn direct(&mut self, id: EntityId) -> Result<Vec<RelationEdge>, Error> {
        let mut edges = Vec::new();
        for &kind in &self.inputs.relations {
            edges.extend(
                targets(self.rows, id, kind)?
                    .into_iter()
                    .map(|to| RelationEdge::new(kind, id, to)),
            );
            edges.extend(
                sources(self.rows, id, kind)?
                    .into_iter()
                    .map(|from| RelationEdge::new(kind, from, id)),
            );
        }
        Ok(edges)
    }

    fn links(&mut self, id: EntityId) -> Result<Vec<EntityId>, Error> {
        let mut links = Vec::new();
        if !self.inputs.links.is_empty() {
            self.rows.scan(&self.posting(id).items_range(), |key, _| {
                links.push(key.item())
            })?;
        }
        Ok(links)
    }

    fn stored(&mut self, id: EntityId) -> Result<Option<ComponentLink>, Error> {
        let Some(row) = self.rows.get(&self.posting(id))? else {
            return Ok(None);
        };
        let [a, b, Value::Bool(participates)] = row.fields()? else {
            return Err(Error::Corrupt("component incidence"));
        };
        let end = |v: &Value| {
            if let Value::Entity(member) = v {
                Ok(Some(*member))
            } else if v == &Value::Bool(false) {
                Ok(None)
            } else {
                Err(Error::Corrupt("component endpoint"))
            }
        };
        Ok(Some(ComponentLink {
            from: end(a)?,
            to: end(b)?,
            participates: *participates,
        }))
    }

    fn current(&mut self, id: EntityId, link: &LinkInputs) -> Result<Option<ComponentLink>, Error> {
        if locate(self.rows, id)?.is_none() {
            return Ok(None);
        };
        let parent = owner(self.rows, id, link.via)?;
        let mut end = |field| {
            let (authored, present) = match self.rows.aspect_cell(id, field)?.as_deref() {
                None => (None, false),
                Some([Value::Entity(member)]) if member.table() == self.group.row => {
                    (Some(*member), locate(self.rows, *member)?.is_some())
                }
                _ => return Err(Error::Schema("invalid component endpoint")),
            };
            // A restored member must find even an unchanged weak link
            // through its posting, then pass the owner check again.
            let (posting, live) = link_endpoint(authored, present);
            if let Some(member) = live
                && owner(self.rows, member, self.group.via)? != parent
            {
                return Err(Error::Law {
                    law: GraphBreach::SamePartition,
                    entity: id,
                });
            }
            Ok(posting)
        };
        Ok(Some(ComponentLink {
            from: end(link.from)?,
            to: end(link.to)?,
            participates: flag(self.rows, id, link.participates, true)?,
        }))
    }

    fn replace(
        &mut self,
        id: EntityId,
        old: Option<ComponentLink>,
        next: Option<ComponentLink>,
    ) -> Result<(), Error> {
        if old == next {
            return Ok(());
        }
        if let Some(link) = old {
            for end in [link.from, link.to].into_iter().flatten() {
                self.rows.delete(self.posting(end).with_item(id))?;
            }
        }
        if let Some(link) = next {
            let encode = |end: Option<EntityId>| end.map_or(Value::Bool(false), Value::Entity);
            self.rows.put(
                self.posting(id),
                cell(vec![
                    encode(link.from),
                    encode(link.to),
                    Value::Bool(link.participates),
                ]),
            )?;
            for end in [link.from, link.to].into_iter().flatten() {
                self.rows
                    .put(self.posting(end).with_item(id), cell(Vec::new()))?;
            }
        } else {
            self.rows.delete(self.posting(id))?;
        }
        Ok(())
    }

    fn load(&mut self, graph: &mut Components, range: Load) -> Result<(), Error> {
        match range {
            Load::Members(label) => {
                let missing = || Error::Corrupt("missing component directory");
                let row = self
                    .rows
                    .get(&self.group.reverse(label))?
                    .ok_or_else(missing)?;
                let (owner, _) = self.group.component_address(&row)?;
                let key = GroupInputs::encode(&vec![Value::Entity(label)])?;
                let row = self.rows.get(&self.group.address(owner, &key))?;
                let group = self
                    .group
                    .prior(row.as_ref(), &key)?
                    .0
                    .ok_or_else(missing)?;
                self.rows
                    .scan(&self.group.members(group).items_range(), |key, _| {
                        graph.restore(key.item(), label)
                    })?;
            }
            Load::Incident(member) => {
                let mut edges = Vec::new();
                for edge in self.direct(member)? {
                    self.restore(graph, edge.from())?;
                    self.restore(graph, edge.to())?;
                    edges.push(Edit::Relation(edge, true));
                }
                for row in self.links(member)? {
                    let link = self
                        .stored(row)?
                        .ok_or(Error::Corrupt("missing component incidence"))?;
                    for end in [link.from, link.to].into_iter().flatten() {
                        self.restore(graph, end)?;
                    }
                    edges.push(Edit::Link(row, Some(link)));
                }
                graph.restore_edges(edges);
            }
        }
        Ok(())
    }

    fn prepare(&mut self, graph: &mut Components, delta: &mut Delta) -> Result<Vec<Edit>, Error> {
        let mut edits = Vec::new();
        let mut before = Vec::new();
        let mut links = BTreeSet::new();
        for &id in &delta.rows {
            if id.table() != self.group.row {
                links.insert(id);
                continue;
            }
            self.restore(graph, id)?;
            let role = if locate(self.rows, id)?.is_none() {
                Edit::Remove(id)
            } else if flag(self.rows, id, self.inputs.prescribed, false)? {
                Edit::Prescribed(id)
            } else {
                Edit::Mobile(id)
            };
            edits.push(role);
            links.extend(self.links(id)?);
            for edge in self.direct(id)? {
                delta.relations.entry(edge).or_insert(true);
            }
        }
        for (&edge, &was) in &delta.relations {
            self.restore(graph, edge.from())?;
            self.restore(graph, edge.to())?;
            if was {
                before.push(Edit::Relation(edge, true));
            }
            let present = self
                .rows
                .contains(&out_key(edge.from(), edge.relation(), edge.to()))?;
            if present
                && owner(self.rows, edge.from(), self.group.via)?
                    != owner(self.rows, edge.to(), self.group.via)?
            {
                return Err(Error::Law {
                    law: GraphBreach::SamePartition,
                    entity: edge.from(),
                });
            }
            edits.push(Edit::Relation(edge, present));
        }
        for id in links {
            let layout = self
                .inputs
                .links
                .get(&id.table())
                .ok_or(Error::Corrupt("unknown component link"))?;
            let old = self.stored(id)?;
            let next = self.current(id, layout)?;
            for link in old.into_iter().chain(next) {
                for end in [link.from, link.to].into_iter().flatten() {
                    self.restore(graph, end)?;
                }
            }
            self.replace(id, old, next)?;
            before.push(Edit::Link(id, old));
            edits.push(Edit::Link(id, next));
        }
        graph.restore_edges(before);
        Ok(edits)
    }
}

pub(super) fn repair(
    tx: &mut Tx,
    group: &GroupInputs,
    inputs: &ComponentInputs,
    mut delta: Delta,
    canonical: bool,
) -> Result<BTreeMap<EntityId, Option<EntityId>>, Error> {
    let mut graph = Components::default();
    let mut frontier = Frontier {
        rows: &mut tx.rows,
        group,
        inputs,
    };
    let edits = frontier.prepare(&mut graph, &mut delta)?;
    let result = graph.repair(edits, |graph, range| frontier.load(graph, range))?;
    if canonical && tx.schema.tracing_settlement() {
        for (number, _) in tx.schema.derived_for_table(group.table()) {
            tx.schema
                .count_components(number, result.splits, result.joins, &result.visits);
        }
    }
    // Even a stable label may have moved to a new disclosure owner.
    let mut members: BTreeMap<_, _> = result
        .changes
        .into_iter()
        .map(|(id, (_, next))| (id, next))
        .collect();
    for id in delta.rows.into_iter().filter(|id| id.table() == group.row) {
        members.entry(id).or_insert_with(|| graph.label(id));
    }
    Ok(members)
}
