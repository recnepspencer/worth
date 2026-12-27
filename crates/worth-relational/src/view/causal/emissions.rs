//! Emitted fields share their writer's distance. Their own readers
//! continue from the field key, including readers of another row set.
use super::{signal, CausalBudget, DerivedState, Disclosure, Error, ReadView, Reads, RowKey};
use crate::derived::Target;
use crate::rows::{ownership, source_record, EmissionSource, OwnershipRow, Scope, SystemCluster};
use std::collections::{BTreeMap, BTreeSet};

impl ReadView {
    pub(super) fn writer(
        &self,
        key: RowKey,
        access: &Disclosure<'_>,
    ) -> Result<Option<RowKey>, Error> {
        if self.schema.produces(key.aspect()) {
            return Ok(None);
        }
        let id = key.entity();
        let Some(output) = self.schema.emitter(id.table()) else {
            return Ok(None);
        };
        let Some(source) = self.rows().get(&source_record(id))? else {
            return Ok(None);
        };
        let subject = EmissionSource::decode(source.cell())?.subject;
        self.disclosed_key((subject, output), access)
    }

    pub(super) fn affected(
        &self,
        state: &DerivedState,
        seed: RowKey,
        reads: &Reads,
        access: &Disclosure<'_>,
        fuel: CausalBudget,
    ) -> Result<BTreeMap<RowKey, usize>, Error> {
        let impact = state
            .graph
            .impact_rows(state.source, reads, |node| state.output_of(node))
            .map_err(signal)?;
        let mut pending = BTreeSet::from([(0, seed)]);
        let mut outputs = BTreeMap::new();
        let mut visited = BTreeSet::new();
        while let Some((base, key)) = pending.pop_first() {
            if !visited.insert(key) || base >= fuel.max_depth {
                continue;
            }
            self.check_readers(state, key, access)?;
            let remaining = CausalBudget {
                max_depth: fuel.max_depth - base,
                ..fuel
            };
            let cone = impact(key, remaining).map_err(signal)?;
            for (distance, out) in cone.readers {
                let depth = base + distance;
                if outputs.get(&out).is_some_and(|&prior| prior <= depth) {
                    continue;
                }
                outputs.insert(out, depth);
                let Some((decl_num, decl)) = self.schema.producer(out.aspect()) else {
                    continue;
                };
                if decl.emission_tables().is_empty() {
                    continue;
                }
                let is_child_node = out.scope() == Scope::Volatile
                    && out.cluster() == SystemCluster::Emissions.id();
                if is_child_node {
                    if self
                        .disclosed_key((out.entity(), out.aspect()), access)?
                        .is_none()
                    {
                        continue;
                    }
                } else if self.disclosed_key((out.entity(), out.aspect()), access)? != Some(out) {
                    continue;
                }
                let child_locals = if is_child_node {
                    Some(emitted_locals_of_child(
                        state,
                        Target::child(decl_num, out.entity(), out.item()),
                    )?)
                } else {
                    None
                };
                let range = ownership(out.entity(), out.aspect()).items_range();
                self.rows().scan_while(&range, |entry, cell| {
                    let child = entry.item();
                    if !decl.emission_tables().contains(&child.table()) {
                        return Ok(true);
                    }
                    if let Some(locals) = &child_locals {
                        let owned = OwnershipRow::decode(cell.cell())?;
                        if !locals.contains(&(child.table().get(), owned.key)) {
                            return Ok(true);
                        }
                    }
                    for aspect in self.schema.aspect_ids() {
                        if self.schema.produces(aspect) {
                            continue;
                        }
                        if let Some(field) = self.disclosed_key((child, aspect), access)? {
                            outputs
                                .entry(field)
                                .and_modify(|d| *d = depth.min(*d))
                                .or_insert(depth);
                            pending.insert((depth, field));
                        }
                    }
                    Ok(true)
                })?;
            }
        }
        Ok(outputs)
    }
}

fn emitted_locals_of_child(
    state: &DerivedState,
    root_child: Target,
) -> Result<BTreeSet<crate::schema::Local>, Error> {
    let mut locals = BTreeSet::new();
    let mut pending = vec![root_child];
    while let Some(target) = pending.pop() {
        let Some(node) = state.node_of(target) else {
            continue;
        };
        if let Some(Ok((_, emitted))) = state.graph.peek(node).map_err(signal)? {
            locals.extend(emitted.rows.keys().cloned());
            let sub_depth = target.depth().saturating_add(1);
            for key in emitted.children.keys() {
                pending.push(Target::slot(target.0, target.1, sub_depth, key.as_bytes()));
            }
        }
    }
    Ok(locals)
}
