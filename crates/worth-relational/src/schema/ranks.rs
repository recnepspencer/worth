//! Bind stages along the validated emission forest before any graph is built.
//! Only roots claim ranks. A child table's prefix is keyed by
//! the inherited position and the identity of each individual subject.
use super::{Catalog, DerivedDecl, Order};
use crate::Error;
use std::collections::{btree_map::Entry, BTreeMap};
use std::sync::Arc;
use worth_id::{SchemaAspectId, TableId};

/// When a producer's output settles. Every rank of every ranked stage
/// settles before the first terminal stage.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) enum Phase {
    Ranked(u16),
    Terminal(u16),
}

impl super::Schema {
    pub(crate) fn has_rank_parents(&self) -> bool {
        !self.0.rank_parents.is_empty()
    }

    pub(crate) fn inherits_rank(&self, table: TableId) -> bool {
        self.emitted(table) || self.rank_parent(table).is_some()
    }

    pub(crate) fn moves_inherited_rank(&self, field: SchemaAspectId) -> bool {
        self.0
            .rank_parents
            .iter()
            .any(|(&table, &via)| via == field || self.rank_field(table) == Some(field))
    }

    pub(crate) fn rank_parent(&self, table: TableId) -> Option<SchemaAspectId> {
        self.0.rank_parents.get(&table).copied()
    }
}

fn local_orders(catalog: &mut Catalog) -> Result<BTreeMap<TableId, Vec<usize>>, Error> {
    let aspect = |id: &SchemaAspectId| catalog.aspects.get(id).ok_or(Error::UnknownAspect(*id));
    let stored = |field, table| {
        catalog
            .aspects
            .get(&field)
            .is_some_and(|a| a.table() == table && a.width() == 1)
            && !catalog.derived.iter().any(|d| d.output == field)
    };
    let indexes = &mut catalog.ranks;
    let mut owners = BTreeMap::new();
    let mut subjects = BTreeMap::<_, Vec<_>>::new();
    for (n, decl) in catalog.derived.iter().enumerate() {
        let output = aspect(&decl.output)?;
        let table = output.table();
        subjects.entry(table).or_default().push(n);
        if decl.terminal.is_some()
            && (!decl.keyed() || decl.fixed.is_some() || !matches!(decl.order, Order::Unranked))
        {
            return Err(Error::Schema(
                "terminal rows require an unstaged keyed producer",
            ));
        }
        if let Order::Index(field) = decl.order {
            if catalog.classes.child(table).is_none()
                || !stored(field, table)
                || output.index_sources() != [field]
            {
                return Err(Error::Schema(
                    "rank requires an authored field on an owned table",
                ));
            }
            if indexes.insert(table, field).is_some() {
                return Err(Error::Schema("one rank index per subject table"));
            }
        }
    }
    // Check local rank declarations before filling in implicit writer stages.
    for decl in &catalog.derived {
        if let Order::Ranked { field, owner, .. } = decl.order {
            let table = aspect(&decl.output)?.table();
            let root = aspect(&field)?.table();
            // Direct relational declarations can supply the root reference
            // through a ranked stage without an owner-partitioned index.
            if indexes.get(&root) == Some(&field) && stored(owner, root) {
                Arc::make_mut(&mut catalog.classes).bind_reference(root, owner)?;
            }
            if catalog.emitted.contains_key(&table) && root != table {
                continue;
            }
            if root != table {
                if indexes.contains_key(&table)
                    || catalog.emitted.contains_key(&root)
                    || catalog.classes.class_of(table) != catalog.classes.class_of(root)
                    || catalog.classes.child(table).is_none()
                {
                    return Err(Error::Schema("rank parent must share the disclosure owner"));
                }
                catalog.rank_parents.insert(table, owner);
            }
            if indexes.get(&root) != Some(&field)
                || !stored(owner, table)
                || owners
                    .insert(table, (field, owner))
                    .is_some_and(|prior| prior != (field, owner))
            {
                return Err(Error::Schema(
                    "ranked outputs require one shared index and owner",
                ));
            }
        }
    }

    Ok(subjects)
}

pub(super) fn bind(catalog: &mut Catalog) -> Result<(), Error> {
    let subjects = local_orders(catalog)?;
    // Every emitted table has one writer and the emission graph is acyclic.
    // Visit parents first, independent of producer registration order.
    let mut pending: Vec<_> = subjects
        .keys()
        .filter(|t| !catalog.emitted.contains_key(t))
        .map(|&table| (table, Order::Unranked, false))
        .collect();
    let mut projections = Vec::new();
    while let Some((table, parent, terminal_parent)) = pending.pop() {
        let Some(outputs) = subjects.get(&table) else {
            continue;
        };
        for &n in outputs {
            let decl = catalog
                .derived
                .get_mut(n)
                .ok_or(Error::Schema("unknown writer"))?;
            if decl.keyed() && terminal_parent && decl.terminal.is_none() {
                return Err(Error::Schema(
                    "a writer on a terminal row requires a later terminal stage",
                ));
            }
            if decl.terminal.is_some()
                && !terminal_parent
                && catalog.emitted.contains_key(&table)
                && !matches!(parent, Order::Ranked { .. })
            {
                return Err(Error::Schema(
                    "terminal subjects require a ranked emitting writer",
                ));
            }
            let mut next = if catalog.emitted.contains_key(&table) {
                inherit(decl, parent, catalog.ranks.get(&table).copied())?
            } else {
                decl.order
            };
            // The authored child's owner leads to its parent. Descendants
            // already carry that root and need its disclosure owner instead.
            if catalog.rank_parents.contains_key(&table)
                && !decl.emits.is_empty()
                && let Order::Ranked {
                    field,
                    ref mut owner,
                    ..
                } = next
            {
                let root = catalog
                    .aspects
                    .get(&field)
                    .ok_or(Error::UnknownAspect(field))?
                    .table();
                *owner = catalog
                    .classes
                    .child(root)
                    .and_then(|c| c.reference)
                    .ok_or(Error::Schema("missing rank root disclosure owner"))?;
            }
            if let Order::Ranked { field, stage, .. } = next {
                catalog.phases.insert(decl.output, Phase::Ranked(stage));
                if let Entry::Vacant(slot) = catalog.ranks.entry(table) {
                    slot.insert(field);
                    projections.push(DerivedDecl::inherited_index(table, field));
                }
            }
            if let Some(stage) = decl.terminal {
                let phase = Phase::Terminal(stage);
                catalog.phases.insert(decl.output, phase);
            }
            pending.extend(
                decl.emits
                    .iter()
                    .map(|&child| (child, next, decl.terminal.is_some())),
            );
        }
    }
    for (aspect, index) in projections {
        if Arc::make_mut(&mut catalog.aspects)
            .insert(aspect.id(), aspect)
            .is_some()
        {
            return Err(Error::Schema("inherited rank aspect collision"));
        }
        catalog.derived.push(index);
    }
    Ok(())
}

/// Only ordinary keyed writers inherit the next stage. Terminal readers
/// keep the root provenance of their subjects without a rank ceiling.
fn inherit(
    decl: &mut DerivedDecl,
    parent: Order,
    local: Option<SchemaAspectId>,
) -> Result<Order, Error> {
    let Order::Ranked { field, owner, .. } = parent else {
        return match decl.order {
            Order::Unranked => Ok(Order::Unranked),
            Order::Index(_) | Order::Ranked { .. } => Err(Error::Schema(
                "ranked subject requires a ranked emitting writer",
            )),
        };
    };
    match decl.order {
        Order::Ranked {
            field: key,
            owner: via,
            ..
        } => {
            if (key, via) != (field, owner) && !(key != field && local == Some(key)) {
                return Err(Error::Schema("expected the rank of the emitting root"));
            }
        }
        Order::Unranked if decl.keyed() && decl.terminal.is_none() => {}
        Order::Unranked | Order::Index(_) => return Ok(decl.order),
    }
    decl.order = Order::Ranked {
        field,
        owner,
        stage: 0,
    };
    Ok(decl.order)
}

pub(crate) struct TopologicalRank {
    pub(crate) table: TableId,
    pub(crate) field: SchemaAspectId,
    pub(crate) owner: u32,
    pub(crate) edges: Vec<u32>,
}

impl super::SchemaBuilder {
    /// Maintain the authored u64 rank index of `table` within each target
    /// of `owner`. Each edge kind orders its source before its target.
    pub fn topological_rank(
        mut self,
        table: TableId,
        field: SchemaAspectId,
        owner: u32,
        edges: &[u32],
    ) -> Self {
        self.1.push(TopologicalRank {
            table,
            field,
            owner,
            edges: edges.to_vec(),
        });
        self
    }
}

impl super::Schema {
    /// Whether this application row stores a graph-maintained position.
    pub fn is_topological_rank(&self, key: &crate::RowKey) -> bool {
        key.bundled()
            && self
                .topological_ranks()
                .get(&key.entity().table())
                .is_some_and(|rule| rule.field == key.aspect())
    }

    pub(crate) fn topological_ranks(&self) -> &BTreeMap<TableId, TopologicalRank> {
        &self.0.topological
    }
}

pub(super) fn bind_topological(
    catalog: &mut Catalog,
    rules: Vec<TopologicalRank>,
) -> Result<(), Error> {
    for mut rule in rules {
        let table = rule.table;
        let Some(class) = catalog.classes.child(table) else {
            return Err(Error::Schema(
                "topological ranks require a disclosure owner",
            ));
        };
        if catalog.ranks.get(&table) != Some(&rule.field)
            || catalog.emitted.contains_key(&table)
            || catalog.rank_parents.contains_key(&table)
        {
            return Err(Error::Schema(
                "topological rank must be the authored root rank",
            ));
        }
        let relation = |kind| {
            catalog
                .relations
                .get(&kind)
                .ok_or(Error::UnknownRelation(kind))
        };
        let owner = relation(rule.owner)?;
        if owner.from() != table
            || owner.to() != class.owner
            || owner.symmetric()
            || catalog.emitted_links.contains_key(&rule.owner)
        {
            return Err(Error::Schema("invalid topological rank owner relation"));
        }
        rule.edges.sort_unstable();
        rule.edges.dedup();
        if rule.edges.is_empty() {
            return Err(Error::Schema("topological order requires causal edges"));
        }
        for &kind in &rule.edges {
            let edge = relation(kind)?;
            if edge.from() != table
                || edge.to() != table
                || edge.symmetric()
                || catalog.emitted_links.contains_key(&kind)
            {
                return Err(Error::Schema("invalid topological rank edge relation"));
            }
        }
        // Only the causal graph is authoritative. Resolve even a manual
        // rank provisionally, then normalize the merged graph before use.
        let rank = Arc::make_mut(&mut catalog.aspects)
            .get_mut(&rule.field)
            .ok_or(Error::UnknownAspect(rule.field))?;
        *rank = rank.clone().merged(super::MergeLaw::LastWriterWins);
        if catalog.topological.insert(table, rule).is_some() {
            return Err(Error::Schema("only one topological rank per table"));
        }
    }
    Ok(())
}
