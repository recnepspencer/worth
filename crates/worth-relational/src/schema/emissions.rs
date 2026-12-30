use super::{Catalog, Order};
use crate::Error;
use std::sync::Arc;
use worth_id::SchemaAspectId;

/// A table has one parent writer, so following parents must end at an
/// authored root. Reject cycles before any callback can mint a subject.
pub(super) fn bind_emissions(catalog: &mut Catalog) -> Result<(), Error> {
    let mut parents = std::collections::BTreeMap::new();
    for (&aspect, &owner) in &catalog.index_owners {
        let table = catalog
            .aspects
            .get(&aspect)
            .ok_or(Error::UnknownAspect(aspect))?
            .table();
        if catalog.classes.child(table).is_some() {
            Arc::make_mut(&mut catalog.classes).bind_reference(table, owner)?;
        }
    }
    let mut roots = std::collections::BTreeSet::new();
    for decl in &catalog.derived {
        for &(table, reference) in &decl.partitions {
            Arc::make_mut(&mut catalog.classes).bind_reference(table, reference)?;
        }
        for &kind in &decl.links {
            let r = catalog
                .relations
                .get(&kind)
                .ok_or(Error::UnknownRelation(kind))?;
            if r.owned()
                || r.identified().is_some()
                || r.on_delete() == worth_value::DeleteRule::Cascade
                || catalog.emitted_links.insert(kind, decl.output).is_some()
            {
                return Err(Error::Schema(
                    "a producer exclusively owns anonymous non-cascading links",
                ));
            }
        }
        if decl.keyed()
            && catalog
                .aspects
                .get(&decl.output)
                .ok_or(Error::UnknownAspect(decl.output))?
                .policies()
                .iter()
                .any(|p| *p != worth_authz::FieldPolicy::Open)
        {
            return Err(Error::Schema("emitted row existence requires open inputs"));
        }
        for &table in &decl.emits {
            let output = catalog
                .aspects
                .get(&decl.output)
                .ok_or(Error::UnknownAspect(decl.output))?;
            if !catalog.tables.contains(&table) {
                return Err(Error::UnknownTable(table));
            }
            if catalog.emitted.insert(table, decl.output).is_some() {
                return Err(Error::Schema("two writers emit the same table"));
            }
            let class = catalog.classes.child(table);
            if catalog.principal == Some(table)
                || catalog.classes.class_of(table) == Some(table)
                || class.is_some_and(|c| {
                    c.reference.is_none()
                        || catalog.classes.class_of(output.table()) != Some(c.owner)
                })
                || catalog.relations.values().any(|r| {
                    (r.owned() && r.to() == table)
                        || r.identified()
                            .and_then(|id| catalog.aspects.get(&id))
                            .is_some_and(|a| a.table() == table)
                        || (r.from() == table
                            && r.on_delete() == worth_value::DeleteRule::Cascade
                            && !class.is_some_and(|c| c.via == r.kind()))
                })
            {
                return Err(Error::Schema(
                    "emitted rows require exclusive producer ownership",
                ));
            }
            if decl.disclose {
                roots.insert(output.table());
            }
            parents.insert(table, output.table());
        }
    }
    let witnessed = check_witnessed(catalog)?;
    'tables: for (table, &output) in &catalog.emitted {
        let mut next = table;
        for _ in 0..=parents.len() {
            let Some(parent) = parents.get(next) else {
                break;
            };
            if parent == table {
                // Plan::bind reports the canonical cycle using subject edges.
                continue 'tables;
            }
            next = parent;
        }
        // A writer may own a disclosure class, but its witnessed outputs
        // have no inherited owner edge. Their entire witness set governs access.
        if witnessed.contains(table) {
            continue;
        }
        // One inherited edge goes directly to the authored class owner,
        // even through several levels of emitted subjects.
        let Some(owner) = catalog
            .classes
            .class_of(*next)
            .or_else(|| roots.get(next).copied())
        else {
            continue;
        };
        // An explicitly co-disclosed child already has its inherited
        // relation. Settlement owns both halves, just as for implicit vias.
        if let Some(class) = catalog.classes.child(*table) {
            if class.owner != owner || catalog.emitted_links.insert(class.via, output).is_some() {
                return Err(Error::Schema("conflicting emitted disclosure relation"));
            }
            continue;
        }
        let via = worth_id::name_id("emitted-owner", &table.get().to_string());
        let relation = super::RelationDecl::new(via, *table, owner).laws(&[
            worth_value::GraphLaw::Cardinality {
                max_out: Some(1),
                max_in: None,
            },
            worth_value::GraphLaw::SamePartition,
            worth_value::GraphLaw::OnDelete(worth_value::DeleteRule::Cascade),
        ]);
        if catalog.relations.insert(via, relation).is_some()
            || catalog
                .policy
                .inheriting()
                .contains(&worth_authz::RelationKind::new(via))
        {
            return Err(Error::Schema("emitted owner relation collision"));
        }
        Arc::make_mut(&mut catalog.classes).declare(*table, owner, via);
        catalog.policy = std::mem::take(&mut catalog.policy)
            .inherit_through(worth_authz::RelationKind::new(via));
        catalog.emitted_links.insert(via, output);
    }
    Ok(())
}

impl super::Schema {
    /// The witness cluster shares one format. Only records for an authored
    /// table travel with the row. Producers regenerate their own records.
    pub fn merges_raw(&self, key: &crate::rows::RowKey) -> Result<bool, Error> {
        use crate::rows::{ClusterSpec, RowMergeMode, SystemCluster, NO_ITEM};
        if key.cluster() == SystemCluster::Witnesses.id() {
            let row = if key.item() == NO_ITEM {
                key.entity()
            } else {
                key.item()
            };
            return Ok(self.authored_witnesses(row.table()));
        }
        Ok(ClusterSpec::of(key)?.merge == RowMergeMode::Raw)
    }
}

impl super::SchemaBuilder {
    /// An authored table whose rows always name their disclosure witnesses.
    pub fn authored_witnesses(mut self, table: worth_id::TableId) -> Self {
        self.0.authored_witnesses.insert(table);
        self
    }
}

/// What else could tell a reader of a settled row it may not see: an edge
/// or a unique key on it, a grant through a disclosure class, or an authored
/// writer's row beneath it.
fn check_witnessed(
    catalog: &Catalog,
) -> Result<std::collections::BTreeSet<worth_id::TableId>, Error> {
    let mut settled = catalog.authored_witnesses.clone();
    if settled.iter().any(|t| {
        !catalog.tables.contains(t)
            || catalog.emitted.contains_key(t)
            || catalog.principal == Some(*t)
    }) {
        return Err(Error::Schema(
            "authored witnesses require an independent table",
        ));
    }
    for decl in catalog.derived.iter().filter(|decl| decl.witnessed) {
        if decl.emits.is_empty()
            || !decl.links.is_empty()
            || !decl.partitions.is_empty()
            || decl.disclose
            || !matches!(decl.order, Order::Unranked)
        {
            return Err(Error::Schema(
                "a settled row is disclosed by its witnesses alone",
            ));
        }
        settled.extend(decl.emits.iter().copied());
    }
    let within = |aspect: &SchemaAspectId| {
        let decl = catalog.aspects.get(aspect);
        decl.is_some_and(|decl| settled.contains(&decl.table()))
    };
    let linked = |r: &super::RelationDecl| [r.from(), r.to()].iter().any(|t| settled.contains(t));
    if settled
        .iter()
        .any(|&table| catalog.classes.class_of(table).is_some())
        || catalog.relations.values().any(linked)
        || catalog.unique.iter().any(|key| within(&key.aspect))
        || (catalog.derived.iter()).any(|d| d.keyed() && !d.witnessed && within(&d.output))
    {
        return Err(Error::Schema(
            "a settled row has no class, relation, unique key or authored child",
        ));
    }
    Ok(settled)
}
