//! Program assembly, part two: the declarations that use stored rows
//! (actions, queries, producers, indexes, rules).

use std::collections::BTreeMap;

use worth_authz::{FieldPolicy, RowFilter};
use worth_value::ValueKind;

use super::assemble::Catalog;
use crate::{
    ActionWrite, CompareOp, EntityDecl, Error, FieldDecl, FieldId, IndexDecl, IndexKind,
    ProducerDecl, QueryDecl,
};

/// Checks every use and returns each query's admitted filter.
pub(super) fn check_uses(
    catalog: &Catalog<'_>,
    indexes: &mut Vec<IndexDecl>,
) -> Result<BTreeMap<&'static str, RowFilter>, Error> {
    let parts = catalog.parts;
    let mut emitted = std::collections::BTreeSet::new();
    for producer in parts.producers {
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
    let mut filters = BTreeMap::new();
    for query in parts.queries {
        if let Some(filter) = check_query(catalog, query, indexes)? {
            filters.insert(query.name(), filter);
        }
    }
    for producer in parts.producers {
        check_producer(catalog, producer)?;
    }
    let mut units = BTreeMap::new();
    for index in indexes.iter() {
        if let IndexKind::GroupSum { amount, unit, .. } = index.kind()
            && units
                .insert((index.on(), amount), unit)
                .is_some_and(|previous| previous != unit)
        {
            return Err(Error::invalid(
                index.name(),
                "one amount field has one fixed unit",
            ));
        }
        index.validate(catalog.fields(index.name(), index.on())?)?;
    }
    let mut floors = std::collections::BTreeSet::new();
    for rule in parts.rules {
        let entity = catalog.entity(rule.name(), rule.entity())?;
        let crate::RuleInput::Nonnegative {
            index,
            owner: class,
        } = rule.input()
        else {
            continue;
        };
        let IndexKind::GroupSum {
            owner,
            bucket,
            amount,
            ..
        } = index.kind()
        else {
            return Err(Error::invalid(
                rule.name(),
                "nonnegative requires a group sum",
            ));
        };
        if entity.table() != rule.table()
            || index.on() != rule.entity()
            || !indexes.contains(&index)
            || !floors.insert((rule.table(), owner, bucket, amount))
        {
            return Err(Error::invalid(
                rule.name(),
                "expected one floor on a declared group sum",
            ));
        }
        // The group's owner is the entity the grouping field references,
        // exactly as the program declares it, never a same-named twin.
        let via = entity.field_decls().get(usize::from(owner));
        if via.and_then(|field| field.shape().target()) != Some(class.name())
            || catalog.entity(rule.name(), class.name())? != &class
        {
            return Err(Error::invalid(rule.name(), "foreign group class"));
        }
    }
    Ok(filters)
}

fn check_query(
    catalog: &Catalog<'_>,
    query: &QueryDecl,
    indexes: &mut Vec<IndexDecl>,
) -> Result<Option<RowFilter>, Error> {
    let entity = catalog.entity(query.name(), query.from())?;
    for field in query.selected() {
        query_field(query, entity, *field, "a selected field")?;
    }
    for key in query.order_decls() {
        let shape = query_field(query, entity, key.field(), "a sort key")?.shape();
        if shape.policy() == FieldPolicy::Secret {
            return Err(Error::invalid(
                query.name(),
                "a sort key orders by a secret field; secrets never position rows",
            ));
        }
    }
    for param in query.param_decls() {
        let what = format!("parameter `{}`", param.name());
        let field = query_field(query, entity, param.field(), &what)?;
        let shape = field.shape();
        if shape.policy() == FieldPolicy::Secret {
            return Err(Error::invalid(
                query.name(),
                format!(
                    "parameter `{}` compares a secret field; secrets are never selected by value",
                    param.name()
                ),
            ));
        }
        let refused = match param.op() {
            _ if field.identity().evolves() => Some("compares a field holding an evolving type, whose earlier layouts stay stored as written; read the field and compare its values"),
            CompareOp::Eq | CompareOp::Ne => None,
            CompareOp::StartsWith if shape.kind() != ValueKind::Text => {
                Some("takes a prefix of a field that is not text; compare it with `==` or `!=`")
            }
            CompareOp::Lt
            | CompareOp::Le
            | CompareOp::Gt
            | CompareOp::Ge
            | CompareOp::StartsWith => (!shape.is_key()).then_some(
                "orders a field without an ordered encoding; compare it with `==` or `!=`",
            ),
        };
        if let Some(reason) = refused {
            let message = format!("parameter `{}` {reason}", param.name());
            return Err(Error::invalid(query.name(), message));
        }
    }
    if query.requires_index() {
        require_index(indexes, query, entity)?;
    }
    query.admit_filter(entity)
}

/// A parameter has the type of its field. An optional parameter can be
/// omitted, so it cannot guarantee an index for every call.
fn require_index(
    indexes: &mut Vec<IndexDecl>,
    query: &QueryDecl,
    entity: &EntityDecl,
) -> Result<(), Error> {
    let fields = entity.field_decls();
    let usable = |index: &IndexDecl| {
        index.on() == query.from()
            && index.open_leading_key(fields).is_some_and(|key| {
                fields.get(key).is_some_and(|f| !f.shape().is_optional())
                    && query
                        .param_decls()
                        .iter()
                        .any(|param| param.field().index() == key && param.op() != CompareOp::Ne)
            })
    };
    if indexes.iter().any(usable) {
        return Ok(());
    }
    // Claim hashes enforce uniqueness but cannot narrow an ordered prefix.
    // Append just the missing access path, shared by subsequent queries.
    for unique in entity.unique_decls() {
        let kind = IndexKind::Ordered {
            fields: unique.fields,
        };
        let probe = IndexDecl::new(query.name(), entity.name(), kind);
        if usable(&probe) && probe.validate(fields).is_ok() {
            indexes.push(probe);
            return Ok(());
        }
    }
    Err(Error::QueryRequiresIndex {
        query: query.name(),
    })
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
    if producer.read_set().is_empty() {
        return Err(Error::invalid(
            producer.name(),
            "a producer declares what it reads: `reads(Entity, ...)`",
        ));
    }
    for &row in producer.read_set() {
        catalog.row(producer.name(), row)?;
    }
    if let Some(memo) = producer.memo_footprint() {
        for field in memo.fields() {
            if !producer.read_set().contains(&field.row()) {
                return Err(Error::invalid(
                    producer.name(),
                    format!(
                        "its memo footprint names a field of `{}`, which it does not read",
                        field.row()
                    ),
                ));
            }
        }
    }
    for &partner in producer.coupled_with() {
        let coupled = catalog
            .parts
            .producers
            .iter()
            .find(|candidate| candidate.name() == partner)
            .ok_or_else(|| Error::Undeclared {
                by: producer.name().to_owned(),
                missing: partner.to_owned(),
                list: "producers",
            })?;
        if !coupled.is_required() || !coupled.coupled_with().contains(&producer.name()) {
            return Err(Error::invalid(
                producer.name(),
                format!("coupled outputs settle together, so `{partner}` must be required and coupled back"),
            ));
        }
    }
    Ok(())
}
