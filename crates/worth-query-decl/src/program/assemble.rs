//! Program assembly, part one: names, tables, and the laws of stored rows
//! (entities, records, relations).

use std::collections::{BTreeMap, BTreeSet};

use worth_authz::FieldPolicy;

use super::parts::ProgramParts;
use crate::names::check_name;
use crate::row::FieldDecl;
use crate::{EntityDecl, Error, RecordDecl, RecordPlacement, RelationDecl, RowScope};
use worth_value::{GraphLaw, MergeLaw};

/// Every declaration of a program, indexed by its unique name.
pub(super) struct Catalog<'a> {
    pub(super) parts: &'a ProgramParts,
    pub(super) entities: BTreeMap<&'static str, &'static EntityDecl>,
    pub(super) rows: BTreeMap<&'static str, &'static [FieldDecl]>,
}

impl<'a> Catalog<'a> {
    pub(super) fn new(parts: &'a ProgramParts) -> Result<Self, Error> {
        let mut names = BTreeSet::new();
        let mut claim = |name: &'static str| {
            check_name(name)?;
            if !names.insert(name) {
                let name = name.to_owned();
                return Err(Error::DuplicateName { name });
            }
            Ok(())
        };
        let ProgramParts {
            entities,
            settled,
            path_producers,
            pair_producers,
            records,
            relations,
            topological_ranks: _,
            folds,
            reaches,
            actions,
            queries,
            producers,
            reductions,
            indexes,
            rules,
            naming,
            observed,
            // Named in governance; none is a row or an operation.
            abilities: _,
            branches: _,
            policies: _,
            effects: _, // Named by their types.
        } = *parts;
        let declarations = entities
            .iter()
            .map(|d| (d.name(), d.field_decls()))
            .chain(records.iter().map(|d| (d.name(), d.field_decls())))
            .chain(relations.iter().map(|d| (d.name(), d.field_decls())));
        let mut others = (actions.iter().map(|d| d.name()))
            .chain(folds.iter().map(|d| d.name()))
            .chain(reaches.iter().map(|d| d.name()))
            .chain(queries.iter().map(|d| d.name()))
            .chain(settled.iter().map(|d| d.name()))
            .chain(path_producers.iter().map(|d| d.name()))
            .chain(pair_producers.iter().map(|d| d.name()))
            .chain(producers.iter().map(|d| d.name()))
            .chain(reductions.iter().map(|d| d.name))
            .chain(indexes.iter().map(|d| d.name()))
            .chain(parts.declared_indexes().map(|d| d.name()))
            .chain(rules.iter().map(|d| d.name()))
            .chain(naming.iter().map(|d| d.name()));
        let mut rows = BTreeMap::new();
        for (name, fields) in declarations {
            claim(name)?;
            rows.insert(name, fields);
        }
        others.try_for_each(&mut claim)?;
        for fold in folds {
            fold.validate(entities, relations)?;
        }
        for channel in observed {
            claim(channel.name())?;
            channel.validate()?;
        }
        let mut entities = BTreeMap::new();
        for entity in parts.entities {
            entity.check_tables()?;
            entities.insert(entity.name(), entity);
        }
        super::tables::claim_tables(parts)?;
        let mut kinds = BTreeMap::new();
        for relation in parts.relations {
            if let Some(first) = kinds.insert(relation.kind(), relation.name()) {
                return Err(Error::TableCollision {
                    first: first.to_owned(),
                    second: relation.name().to_owned(),
                });
            }
        }
        Ok(Self {
            parts,
            entities,
            rows,
        })
    }

    pub(super) fn entity(&self, by: &str, name: &'static str) -> Result<&'a EntityDecl, Error> {
        self.entities
            .get(name)
            .copied()
            .ok_or_else(|| Error::Undeclared {
                by: by.to_owned(),
                missing: name.to_owned(),
                list: "entities",
            })
    }

    /// Requires `name` to be a declared entity, record or relation.
    pub(super) fn row(&self, by: &str, name: &'static str) -> Result<&'static [FieldDecl], Error> {
        self.rows
            .get(name)
            .copied()
            .ok_or_else(|| Error::Undeclared {
                by: by.to_owned(),
                missing: name.to_owned(),
                list: "entities`, `records` or `relations",
            })
    }
}

const HOME_TO_BRANCH: &str = "edges cannot point from home rows into branch rows";

/// Whether a row in scope `from` may durably point at a row in scope `to`.
fn may_reference(from: RowScope, to: RowScope) -> bool {
    matches!(
        (from, to),
        (RowScope::Branch, RowScope::Branch | RowScope::Home) | (RowScope::Home, RowScope::Home)
    )
}

pub(super) fn check_rows(catalog: &Catalog<'_>) -> Result<(), Error> {
    let parts = catalog.parts;
    let mut grouped = BTreeSet::new();
    for entity in parts.entities {
        check_fields(catalog, entity.name(), entity.scope(), entity.field_decls())?;
        if let Some(name) = entity.answers()
            && !parts.producers.iter().any(|p| p.name() == name)
        {
            return Err(Error::Undeclared {
                by: entity.name().into(),
                missing: name.into(),
                list: "producers",
            });
        }
        if let Some((at, index)) = entity.deadline() {
            let timestamp = entity.field_decls().get(usize::from(at)).is_some_and(|f| {
                f.identity() == <crate::Timestamp as crate::FieldType>::IDENTITY
                    || f.identity() == <Option<crate::Timestamp> as crate::FieldType>::IDENTITY
            });
            let ordered = entity.index_decls().iter().any(|i| {
                i.name() == index
                    && i.on() == entity.name()
                    && matches!(i.kind(), crate::IndexKind::Ordered { fields } if fields == [at])
            });
            if entity.scope() != RowScope::Branch || !timestamp || !ordered {
                return Err(Error::invalid(entity.name(), "valid_until requires an ordered Timestamp or Option<Timestamp> on a branch entity"));
            }
        }
        check_unique(entity)?;
        let mut groups = BTreeSet::new();
        for group in entity.one_of_decls() {
            check_name(group.group())?;
            if !groups.insert(group.group()) {
                return Err(Error::invalid(
                    entity.name(),
                    format!("the one_of group `{}` is declared twice", group.group()),
                ));
            }
            if group.aspects().len() < 2 {
                return Err(Error::invalid(
                    entity.name(),
                    "a one_of group lists at least two aspects",
                ));
            }
            for &aspect in group.aspects() {
                catalog.row(entity.name(), aspect)?;
                let of = parts
                    .records
                    .iter()
                    .find(|r| r.name() == aspect)
                    .map(RecordDecl::placement);
                if !matches!(of, Some(RecordPlacement::Aspect { of }) if of == entity.name()) {
                    return Err(Error::invalid(
                        aspect,
                        format!("a one_of member must be an aspect of `{}`", entity.name()),
                    ));
                }
                if !grouped.insert(aspect) {
                    return Err(Error::invalid(
                        aspect,
                        "an aspect belongs to at most one one_of group",
                    ));
                }
            }
        }
        check_owner(catalog, entity)?;
    }
    for record in parts.records {
        let scope = match record.placement() {
            RecordPlacement::Aspect { of } => catalog.entity(record.name(), of)?.scope(),
            RecordPlacement::Keyed { scope, key } => {
                let key = key.iter().map(|&index| usize::from(index));
                if key.clone().any(|i| {
                    record
                        .field_decls()
                        .get(i)
                        .is_some_and(FieldDecl::contains_label)
                }) {
                    return Err(Error::invalid(
                        record.name(),
                        "a display label cannot address a record",
                    ));
                }
                check_key(record.name(), record.field_decls(), key, "a record key")?;
                scope
            }
        };
        check_fields(catalog, record.name(), scope, record.field_decls())?;
    }
    parts
        .relations
        .iter()
        .try_for_each(|relation| check_relation(catalog, relation))
}

fn check_fields(
    catalog: &Catalog<'_>,
    row: &'static str,
    scope: RowScope,
    fields: &[FieldDecl],
) -> Result<(), Error> {
    for field in fields {
        let Some(target) = field.shape().target() else {
            continue;
        };
        let target = catalog.entity(row, target)?;
        if !may_reference(scope, target.scope()) {
            return Err(Error::invalid(
                row,
                format!(
                    "field `{}` points from {scope:?} rows into {:?} rows, which outlive or fork differently; keep references within a scope, or from branch rows to home rows",
                    field.name(),
                    target.scope()
                ),
            ));
        }
    }
    Ok(())
}

/// A key: at least one field, each an orderable key that is neither a
/// merged total nor a secret.
fn check_key(
    row: &'static str,
    fields: &[FieldDecl],
    key: impl ExactSizeIterator<Item = usize>,
    what: &str,
) -> Result<(), Error> {
    if key.len() == 0 {
        return Err(Error::invalid(
            row,
            format!("{what} names at least one field"),
        ));
    }
    for index in key {
        let field = fields
            .get(index)
            .ok_or_else(|| Error::invalid(row, format!("{what} names an undeclared field")))?;
        let shape = field.shape();
        if !shape.is_key()
            || shape.merge() == MergeLaw::DeltaSum
            || shape.policy() == FieldPolicy::Secret
        {
            return Err(Error::invalid(
                row,
                format!("field `{}` cannot be in {what}: keys are orderable, not merged totals and not secret", field.name()),
            ));
        }
    }
    Ok(())
}

/// Each unique key is a valid key declared once, either scoped or global:
/// a field set both scoped and global would make the global constraint's
/// existence signal look optional.
fn check_unique(entity: &EntityDecl) -> Result<(), Error> {
    let mut keys: BTreeMap<Vec<usize>, bool> = BTreeMap::new();
    for unique in entity.unique_decls() {
        check_key(
            entity.name(),
            entity.field_decls(),
            unique.fields(),
            "a unique constraint",
        )?;
        let mut key: Vec<usize> = unique.fields().collect();
        key.sort_unstable();
        if key
            .windows(2)
            .any(|pair| matches!(pair, [left, right] if left == right))
        {
            return Err(Error::invalid(
                entity.name(),
                "a unique constraint names one field twice",
            ));
        }
        if let Some(global) = keys.insert(key, unique.is_global()) {
            let reason = if global == unique.is_global() {
                "a unique constraint is declared twice"
            } else {
                "one key is declared both `unique` (within each disclosure scope) and `unique_global` (across scopes); keep exactly one: global uniqueness is an explicit opt-in that reveals existence across scopes"
            };
            return Err(Error::invalid(entity.name(), reason));
        }
    }
    Ok(())
}

fn check_owner(catalog: &Catalog<'_>, entity: &EntityDecl) -> Result<(), Error> {
    let Some(owner) = entity.owner() else {
        return Ok(());
    };
    let parent = catalog.entity(entity.name(), owner.parent())?;
    if parent.scope() != entity.scope() {
        return Err(Error::invalid(
            entity.name(),
            "an owned entity lives in its owner's scope",
        ));
    }
    if let Some(key) = owner.key() {
        if entity
            .field_decls()
            .get(key)
            .is_some_and(FieldDecl::contains_label)
        {
            return Err(Error::invalid(
                entity.name(),
                "a display label cannot address an owned child",
            ));
        }
        check_key(
            entity.name(),
            entity.field_decls(),
            [key].into_iter(),
            "an owned child key",
        )?;
    }
    let mut chain = BTreeSet::from([entity.name()]);
    let mut next = Some(owner.parent());
    while let Some(name) = next {
        if !chain.insert(name) {
            return Err(Error::invalid(
                entity.name(),
                "ownership forms a cycle; an entity cannot own its own ancestor",
            ));
        }
        next = catalog
            .entity(entity.name(), name)?
            .owner()
            .map(|owner| owner.parent());
    }
    Ok(())
}

fn check_relation(catalog: &Catalog<'_>, relation: &RelationDecl) -> Result<(), Error> {
    let from = catalog.entity(relation.name(), relation.from())?;
    let to = catalog.entity(relation.name(), relation.to())?;
    if from.scope() != to.scope() && !relation.has(GraphLaw::CrossContext) {
        return Err(Error::invalid(
            relation.name(),
            "its endpoints live in different row scopes; declare `cross_context` if edges may cross them",
        ));
    }
    if !may_reference(from.scope(), to.scope()) {
        return Err(Error::invalid(relation.name(), HOME_TO_BRANCH));
    }
    check_fields(
        catalog,
        relation.name(),
        from.scope(),
        relation.field_decls(),
    )?;
    let mut max_in = None;
    let mut min_in = None;
    for law in relation.graph_laws() {
        match *law {
            GraphLaw::Cardinality {
                max_out: None,
                max_in: None,
            } => {
                return Err(Error::invalid(
                    relation.name(),
                    "a cardinality law bounds max_out, max_in or both",
                ));
            }
            GraphLaw::Cardinality { max_in: bound, .. } => max_in = bound,
            GraphLaw::MinReachability(bound) => min_in = Some(bound),
            GraphLaw::Acyclic
            | GraphLaw::NoSelfEdge
            | GraphLaw::UniqueEdge
            | GraphLaw::OnDelete(_)
            | GraphLaw::CrossContext
            | GraphLaw::Symmetric
            | GraphLaw::SamePartition
            | GraphLaw::ReachableFrom(_)
            | GraphLaw::Owned => {}
        }
    }
    if let (Some(max_in), Some(min_in)) = (max_in, min_in)
        && min_in > max_in
    {
        return Err(Error::invalid(
            relation.name(),
            "min_reachability exceeds max_in, so no graph satisfies both",
        ));
    }
    Ok(())
}

pub(super) fn check_topological_ranks(catalog: &Catalog<'_>) -> Result<(), Error> {
    let parts = catalog.parts;
    let mut seen = BTreeSet::new();
    for reach in parts.reaches {
        let over = reach.over();
        if !parts.entities.contains(&over)
            || reach.along().is_empty()
            || !parts.topological_ranks.iter().any(|rule| {
                rule.rank_field().row() == over.name()
                    && reach.along().iter().all(|edge| rule.edges().contains(edge))
            })
        {
            return Err(Error::invalid(
                reach.name(),
                "reach requires edges of one installed topological rank on its table",
            ));
        }
    }
    for rule in parts.topological_ranks {
        let field = rule.rank_field();
        let name = field.row();
        let entity = catalog.entity(name, name)?;
        if !seen.insert(name) {
            return Err(Error::invalid(name, "only one topological rank per table"));
        }
        if !entity.field_decls().get(field.index()).is_some_and(|f| {
            f.identity() == <u64 as crate::FieldType>::IDENTITY && !f.is_computed()
        }) || !parts
            .producers
            .iter()
            .any(|p| p.rank().is_some_and(|(rank, _)| rank == field))
        {
            return Err(Error::invalid(
                name,
                "topological order requires the ranked producer's authored u64 field",
            ));
        }
        let owner = rule.owner();
        if owner.is_identifiable()
            || !parts.relations.contains(owner)
            || owner.from() != name
            || entity
                .disclosure_owner()
                .is_none_or(|o| o.owner() != owner.to())
        {
            return Err(Error::invalid(
                name,
                "an anonymous topological owner must link the ranked table to its disclosure owner",
            ));
        }
        if rule.edges().is_empty()
            || rule.edges().iter().any(|edge| {
                edge.is_identifiable()
                    || !parts.relations.contains(edge)
                    || edge.from() != name
                    || edge.to() != name
                    || edge.has(GraphLaw::Symmetric)
            })
        {
            return Err(Error::invalid(
                name,
                "topological edges must be declared anonymous directed relations on the ranked table",
            ));
        }
    }
    Ok(())
}
