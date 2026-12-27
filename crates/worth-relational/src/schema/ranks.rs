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
        .map(|&table| (table, Order::Unranked, None))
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
            if decl.keyed() && terminal_parent.is_some() && decl.terminal <= terminal_parent {
                return Err(Error::Schema(
                    "a writer on a terminal row requires a later terminal stage",
                ));
            }
            if decl.terminal.is_some()
                && terminal_parent.is_none()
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
            pending.extend(decl.emits.iter().map(|&child| (child, next, decl.terminal)));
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
    let Order::Ranked {
        field,
        owner,
        stage,
    } = parent
    else {
        return match decl.order {
            Order::Unranked => Ok(Order::Unranked),
            Order::Index(_) | Order::Ranked { .. } => Err(Error::Schema(
                "ranked subject requires a ranked emitting writer",
            )),
        };
    };
    let stage = match decl.order {
        Order::Ranked {
            field: key,
            owner: via,
            stage: at,
        } => {
            let matches_root = (key, via) == (field, owner);
            let matches_local = key != field && local == Some(key);
            if (!decl.automatic && at <= stage) || !(matches_root || matches_local) {
                return Err(Error::Schema("expected a later stage of the emitting root"));
            }
            at
        }
        Order::Unranked if decl.keyed() && decl.terminal.is_none() => {
            decl.automatic = true;
            let next = stage
                .checked_add(1)
                .ok_or(Error::Schema("no stage after emitting writer"))?;
            decl.order = Order::Ranked {
                field,
                owner,
                stage: next,
            };
            next
        }
        Order::Unranked | Order::Index(_) => return Ok(decl.order),
    };
    Ok(Order::Ranked {
        field,
        owner,
        stage,
    })
}
