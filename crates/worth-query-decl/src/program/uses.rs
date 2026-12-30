//! Program assembly, part two: the declarations that use stored rows
//! (actions, queries, producers, indexes, rules).

use std::collections::BTreeMap;

use worth_authz::FieldPolicy;
use worth_value::ValueKind;

use super::assemble::Catalog;
use super::plan::{install_unique_probes, QueryAccessPlan};
use crate::filter::ExpressionFilter;
use crate::{
    ActionWrite, CompareOp, EntityDecl, Error, FieldDecl, FieldId, IndexDecl, IndexKind, ParamOp,
    ProducerDecl, QueryDecl,
};

/// What assembly resolved of one query: its admitted filter, and how its
/// rows are found.
pub(super) struct ResolvedQuery {
    pub(super) filter: Option<ExpressionFilter>,
    pub(super) access: QueryAccessPlan,
}

/// Checks every use and resolves each query.
pub(super) fn check_uses(
    catalog: &Catalog<'_>,
    indexes: &mut Vec<IndexDecl>,
) -> Result<BTreeMap<&'static str, ResolvedQuery>, Error> {
    let parts = catalog.parts;
    let mut emitted = std::collections::BTreeSet::new();
    for producer in parts.producers {
        for target in producer.target_set() {
            let name = target.name();
            if catalog.entity(producer.name(), name)? != target
                || !matches!(target.emission_key(), Some((_, true)))
                || producer.rank().is_some()
                || producer.emitted().next().is_none()
                || !parts.producers.iter().any(|writer| {
                    writer.is_required()
                        && writer.evaluation() == crate::Evaluation::Fresh
                        && writer.emitted().any(|e| e == name)
                })
            {
                return Err(Error::invalid(producer.name(),
                    format!("targets({name}) requires an unranked requester and a fresh required owner-keyed emitter")));
            }
        }
        for (name, fields, version) in producer.emitted_rows() {
            if catalog.row(producer.name(), name)? != fields {
                return Err(Error::invalid(
                    name,
                    "emitted row fields differ from the registered declaration",
                ));
            }
            if !emitted.insert(name) {
                return Err(Error::invalid(
                    name,
                    "one producer owns an emitted table or relation",
                ));
            }
            if let Some(link) = parts.relations.iter().find(|r| r.name() == name) {
                if !producer.is_required()
                    || link.is_identifiable()
                    || link.has(worth_value::GraphLaw::Owned)
                    || link.on_delete() == worth_value::DeleteRule::Cascade
                {
                    return Err(Error::invalid(
                        name,
                        "a required producer emits anonymous non-owning links",
                    ));
                }
                continue;
            }
            let entity = catalog.entity(producer.name(), name)?;
            if !producer.is_required()
                || entity.emission_key().is_none()
                || entity.disclosure_owner().is_none()
                || entity.version() != version
                || entity.scope() != crate::RowScope::Branch
                || entity.is_principal()
            {
                return Err(Error::invalid(
                    producer.name(),
                    "only a required producer emits ordinary declared branch entities",
                ));
            }
            for field in entity.field_decls() {
                if let Some(bound) = field.linked_relation()
                    && (!emitted.insert(bound)
                        || !parts.relations.iter().any(|r| {
                            r.name() == bound && r.on_delete() == worth_value::DeleteRule::Block
                        }))
                {
                    return Err(Error::invalid(
                        name,
                        "a producer exclusively writes a blocking bound relation",
                    ));
                }
                if let Some(target) = field.shape().target()
                    && catalog.entity(name, target)?.scope() != crate::RowScope::Branch
                {
                    return Err(Error::invalid(
                        name,
                        "emitted references require branch entities",
                    ));
                }
            }
            if parts.entities.iter().any(|other| {
                other
                    .disclosure_owner()
                    .is_some_and(|class| class.owner() == name)
            }) {
                return Err(Error::invalid(
                    name,
                    "an emitted row cannot own a disclosure class",
                ));
            }
            if entity.owner().is_some()
                || parts.relations.iter().any(|r| {
                    (r.to() == name && r.has(worth_value::GraphLaw::Owned))
                        || (r.from() == name && r.on_delete() == worth_value::DeleteRule::Cascade)
                })
            {
                return Err(Error::invalid(
                    name,
                    "cascade deletion cannot own a producer's rows",
                ));
            }
        }
    }
    // An aspect record writes its owning entity's bundle.
    for record in parts.records {
        if let crate::RecordPlacement::Aspect { of } = record.placement()
            && emitted.contains(of)
        {
            emitted.insert(record.name());
        }
    }
    for action in parts.actions {
        if action.written().is_empty() {
            return Err(Error::invalid(
                action.name(),
                "an action declares the rows it writes: `writes(Entity, ...)`",
            ));
        }
        for target in action.written() {
            if emitted.contains(target.row()) {
                return Err(Error::invalid(
                    action.name(),
                    "an action cannot write a producer's rows",
                ));
            }
            let fields = catalog.row(action.name(), target.row())?;
            if let ActionWrite::Field(field) = target
                && field.index() >= fields.len()
            {
                return Err(Error::invalid(
                    action.name(),
                    format!(
                        "writes undeclared field {} of `{}`",
                        field.index(),
                        field.row()
                    ),
                ));
            }
        }
        for field in action.field_decls() {
            if let Some(target) = field.shape().target() {
                catalog.entity(action.name(), target)?;
            }
        }
    }
    let mut queries = Vec::new();
    for query in parts.queries {
        let entity = catalog.entity(query.name(), query.from())?;
        let filter = check_query(query, entity, indexes)?;
        queries.push((query, entity, filter));
    }
    install_unique_probes(indexes, &queries)?;
    // A query label can change as callers come and go. Assign shared
    // unique probes by schema key, then named indexes by declaration name.
    indexes.sort_unstable_by_key(|index| {
        let keys = if let IndexKind::Ordered { fields } = index.kind() {
            fields
        } else {
            &[]
        };
        (index.declared_name(), index.on(), keys)
    });
    for producer in parts.producers {
        for name in producer
            .upstream()
            .iter()
            .chain(&producer.earlier_outputs())
        {
            if !parts
                .producers
                .iter()
                .any(|p| p.is_required() && p.name() == *name)
            {
                return Err(Error::invalid(
                    producer.name(),
                    "uses requires a settled producer",
                ));
            }
        }
        if producer
            .reduction_inputs()
            .iter()
            .any(|d| !parts.reductions.contains(d))
        {
            return Err(Error::invalid(producer.name(), "undeclared reduction"));
        }
        check_producer(catalog, producer)?;
    }
    for index in indexes.iter() {
        index.validate(catalog.indexed(index)?)?;
    }
    let mut units = BTreeMap::new();
    let mut groups = BTreeMap::new();
    for r in parts.reductions {
        r.check(parts.entities)?;
        if groups
            .insert(r.group, (r.row, r.keys))
            .is_some_and(|other| other != (r.row, r.keys))
        {
            return Err(Error::invalid(r.name, "conflicting group definitions"));
        }
        if r.signed
            && units
                .insert((r.row.table(), r.leaf), r.fingerprint)
                .is_some_and(|other| other != r.fingerprint)
        {
            return Err(Error::invalid(
                r.name,
                "one amount field has one fixed unit",
            ));
        }
    }
    let mut floors = std::collections::BTreeSet::new();
    for rule in parts.rules {
        let entity = catalog.entity(rule.name(), rule.entity())?;
        if let crate::RuleInput::Nonnegative { index, owner } = rule.input()
            && (entity != index.row
                || index.owner != &owner
                || !index.signed
                || !parts.reductions.contains(&index)
                || index.leaf.iter().any(|&pos| {
                    entity
                        .field_decls()
                        .get(usize::from(pos))
                        .is_none_or(|f| !f.shape().policy().is_open())
                })
                || !floors.insert((rule.table(), index.keys, index.leaf)))
        {
            return Err(Error::invalid(
                rule.name(),
                "expected one floor on a declared signed reduction with open inputs",
            ));
        }
    }
    // Resolve every query against the complete, canonically ordered set.
    Ok(queries
        .into_iter()
        .map(|(query, entity, filter)| {
            let access = QueryAccessPlan::new(query, entity, filter.as_ref(), indexes);
            (query.name(), ResolvedQuery { filter, access })
        })
        .collect())
}

fn check_query(
    query: &QueryDecl,
    entity: &EntityDecl,
    indexes: &[IndexDecl],
) -> Result<Option<ExpressionFilter>, Error> {
    for field in query.selected() {
        query_field(query, entity, *field, "a selected field")?;
    }
    // A sort key and a parameter both read the field's stored bytes.
    let sorts =
        (query.order_decls().iter()).map(|key| (key.field(), "a sort key".to_owned(), None));
    let params = (query.param_decls().iter()).map(|param| {
        (
            param.field(),
            format!("parameter `{}`", param.name()),
            Some(param.op()),
        )
    });
    for (id, what, op) in sorts.chain(params) {
        let field = query_field(query, entity, id, &what)?;
        let shape = field.shape();
        let refused = match op {
            None if shape.policy() == FieldPolicy::Secret => {
                Some("orders by a secret field; secrets never position rows")
            }
            _ if shape.policy() == FieldPolicy::Secret => {
                Some("compares a secret field; secrets are never selected by value")
            }
            _ if field.identity().evolves() => Some("reads the bytes of a field holding an evolving type, whose earlier layouts stay stored as written; read the field and order or compare its values"),
            None | Some(ParamOp::Compare(CompareOp::Eq | CompareOp::Ne) | ParamOp::Member) => None,
            Some(ParamOp::Overlaps { partition }) => {
                let matches = |index: &IndexDecl| {
                    index.on() == query.from() && matches!(index.kind(),
                        IndexKind::Spatial { field, partition: key }
                            if usize::from(field) == id.index() && key == partition)
                };
                if !indexes.iter().any(matches) {
                    let key = partition.and_then(|at| entity.field_decls().get(usize::from(at)))
                        .map_or(String::new(), |f| format!("{}; ", f.name()));
                    return Err(Error::invalid(query.name(),
                        format!("{what} needs a spatial index spatial({key}{})", field.name())));
                }
                None
            }
            Some(ParamOp::Compare(CompareOp::StartsWith)) if shape.kind() != ValueKind::Text => {
                Some("takes a prefix of a field that is not text; compare it with `==` or `!=`")
            }
            Some(_) => (!shape.is_key()).then_some(
                "orders a field without an ordered encoding; compare it with `==` or `!=`",
            ),
        };
        if let Some(reason) = refused {
            return Err(Error::invalid(query.name(), format!("{what} {reason}")));
        }
    }
    query.admit_filter(entity)
}

/// The field of `query`'s entity that `field` addresses, refusing a field
/// of another row or past the entity's fields.
fn query_field<'e>(
    query: &QueryDecl,
    entity: &'e EntityDecl,
    field: FieldId,
    what: &str,
) -> Result<&'e FieldDecl, Error> {
    let declared = (field.row() == entity.name())
        .then(|| entity.field_decls().get(field.index()))
        .flatten();
    declared.ok_or_else(|| {
        Error::invalid(
            query.name(),
            format!(
                "{what} names field {} of `{}`, not a field of `{}`; bind it with `{}`'s own field constants",
                field.index(),
                field.row(),
                entity.name(),
                entity.name()
            ),
        )
    })
}

fn check_producer(catalog: &Catalog<'_>, producer: &ProducerDecl) -> Result<(), Error> {
    if let (Some(group), Some(member)) = (producer.group, producer.subject_entity()) {
        group.check_fields(&member, catalog.parts.entities)?;
    }
    let asked = producer.asked_inputs();
    let folds = producer.fold_inputs();
    let asks = !(asked.is_empty() && folds.is_empty());
    if asks && !producer.is_asked() {
        return Err(Error::invalid(
            producer.name(),
            "only a producer with a question asks another or reads a fold",
        ));
    }
    let listed = |name: &&str| {
        (catalog.parts.producers.iter()).any(|child| child.name() == *name && child.is_asked())
    };
    if !asked.iter().all(listed)
        || !folds
            .iter()
            .all(|name| catalog.parts.folds.iter().any(|fold| fold.name() == *name))
    {
        return Err(Error::invalid(
            producer.name(),
            "it uses a question or fold the program does not list",
        ));
    }
    if producer.read_set().is_empty() && !asks {
        return Err(Error::invalid(
            producer.name(),
            "declare a field in `reads(Entity::FIELD)`",
        ));
    }
    for row in producer.read_set() {
        if !producer.is_required() && catalog.parts.settled.iter().any(|d| d.name() == row) {
            continue;
        }
        catalog.row(producer.name(), row)?;
    }
    if let Some(field) = producer.undeclared_memo_field() {
        return Err(Error::invalid(
            producer.name(),
            format!(
                "its memo footprint names a field of `{}`, which it does not read",
                field.row()
            ),
        ));
    }
    Ok(())
}
