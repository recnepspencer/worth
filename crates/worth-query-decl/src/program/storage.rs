//! Program assembly, part four: the storage laws the host lowers a program
//! under. Each is a fact of the declaration alone, so it is checked once,
//! here, and `P::declaration()` refuses a program the host could not open:
//! where rows are kept, how keys and indexes disclose, which rules and
//! naming schemes the spine enforces. (Relation payloads and record
//! indexes are declared but not lowered yet; the host still refuses them.)

use std::collections::BTreeMap;

use worth_authz::{FieldPolicy, RowFilter};
use worth_value::{MergeLaw, ValueKind};

use super::assemble::Catalog;
use crate::{
    EntityDecl, Error, Evaluation, FieldDecl, FollowDirection, FollowHop, IndexDecl, IndexKind,
    LineagePosture, NamedKind, NamingSchemeDecl, ProducerDecl, QueryDecl, RecordPlacement,
    RowScope, RuleDecl, RuleInput, MAX_FOLLOW_HOPS,
};

/// Checks the storage laws and returns the disclosure policy of each
/// required producer's output, folded from every field it may read.
pub(super) fn check_storage(
    catalog: &Catalog<'_>,
    filters: &BTreeMap<&'static str, RowFilter>,
) -> Result<BTreeMap<&'static str, FieldPolicy>, Error> {
    let parts = catalog.parts;
    for entity in parts.entities {
        match entity.scope() {
            RowScope::Branch => {
                check_counters(entity)?;
                check_keys(entity)?;
            }
            RowScope::Home | RowScope::Volatile => check_home_entity(entity)?,
        }
    }
    for record in parts.records {
        whole_row(record.name(), record.field_decls())?;
        match record.placement() {
            RecordPlacement::Aspect { of } => {
                if catalog.entity(record.name(), of)?.scope() != RowScope::Branch {
                    return Err(Error::invalid(
                        record.name(),
                        "an aspect belongs to a branch entity; key a record by a home or volatile entity instead",
                    ));
                }
            }
            RecordPlacement::Keyed {
                scope: RowScope::Branch,
                ..
            } => {
                return Err(Error::invalid(
                    record.name(),
                    "a keyed branch record is an entity; declare it with WorthSchema",
                ))
            }
            RecordPlacement::Keyed { .. } => {}
        }
    }
    for rule in parts.rules {
        if catalog.entity(rule.name(), rule.entity())?.scope() != RowScope::Branch {
            return Err(Error::invalid(
                rule.name(),
                "an invariant is declared over a branch entity's rows",
            ));
        }
        check_changes(catalog, rule)?;
        check_follows(catalog, rule)?;
    }
    for index in parts.indexes.iter().chain(parts.declared_indexes()) {
        check_index(catalog, index)?;
    }
    for scheme in parts.naming {
        check_naming(catalog, scheme)?;
    }
    for query in parts.queries {
        check_query_reads(catalog, query, filters.get(query.name()))?;
    }
    let mut produced = BTreeMap::new();
    for producer in parts.producers.iter().filter(|p| p.is_required()) {
        produced.insert(producer.name(), fed(catalog, producer)?);
    }
    Ok(produced)
}

/// Every watch and keyed read must resolve to the exact branch declaration.
fn check_changes(catalog: &Catalog<'_>, rule: &RuleDecl) -> Result<(), Error> {
    let RuleInput::Changes { watch, reads, .. } = rule.input() else {
        return Ok(());
    };
    if watch.is_empty() {
        return Err(Error::invalid(
            rule.name(),
            "a changed-row rule needs a watch",
        ));
    }
    let check = |entity: &EntityDecl| {
        let declared = catalog.entity(rule.name(), entity.name())?;
        if declared != entity || declared.scope() != RowScope::Branch {
            return Err(Error::invalid(
                rule.name(),
                format!(
                    "changed-row rules require the declared branch entity `{}`",
                    entity.name()
                ),
            ));
        }
        Ok(())
    };
    for source in watch {
        source.check(rule.name(), catalog.parts.relations, &check)?;
    }
    reads.iter().try_for_each(check)
}

/// Each path a rule follows takes 1 to [`MAX_FOLLOW_HOPS`] hops, each
/// along a relation the program declares that joins the entity the path
/// stands on to the next the way it is followed, into branch rows of the
/// table the program declares; and no path is followed twice. A rule never
/// reads along an edge the spine does not store, nor into home or volatile
/// rows.
fn check_follows(catalog: &Catalog<'_>, rule: &RuleDecl) -> Result<(), Error> {
    let mut followed = Vec::new();
    for follow in rule.follows() {
        if !(1..=MAX_FOLLOW_HOPS).contains(&follow.depth()) {
            return Err(Error::invalid(
                rule.name(),
                format!("a followed path takes 1 to {MAX_FOLLOW_HOPS} hops; this one takes more"),
            ));
        }
        let mut from = rule.entity();
        for hop in follow.hops() {
            check_hop(catalog, rule, (from, hop))?;
            from = hop.neighbor();
        }
        let key: Vec<_> = (follow.hops())
            .map(|hop| (hop.relation(), hop.direction()))
            .collect();
        if followed.contains(&key) {
            return Err(Error::invalid(
                rule.name(),
                format!(
                    "the path along `{}` is followed the same way twice",
                    follow
                        .hops()
                        .map(|hop| hop.relation())
                        .collect::<Vec<_>>()
                        .join(" -> ")
                ),
            ));
        }
        followed.push(key);
    }
    Ok(())
}

/// One hop of a followed path, from rows of `from`.
fn check_hop(
    catalog: &Catalog<'_>,
    rule: &RuleDecl,
    (from, hop): (&'static str, FollowHop),
) -> Result<(), Error> {
    let relation = (catalog.parts.relations.iter())
        .find(|relation| relation.name() == hop.relation())
        .ok_or_else(|| Error::Undeclared {
            by: rule.name().to_owned(),
            missing: hop.relation().to_owned(),
            list: "relations",
        })?;
    let joins = match hop.direction() {
        FollowDirection::Targets => (relation.from(), relation.to()),
        FollowDirection::Sources => (relation.to(), relation.from()),
    };
    if joins != (from, hop.neighbor()) {
        return Err(Error::invalid(
            rule.name(),
            format!(
                "relation `{}` does not join `{from}` to `{}` the way the rule follows it",
                relation.name(),
                hop.neighbor()
            ),
        ));
    }
    let neighbor = catalog.entity(rule.name(), hop.neighbor())?;
    if neighbor.table() != hop.neighbor_table() {
        return Err(Error::invalid(
            rule.name(),
            format!(
                "the rule reaches `{}` rows in another table than the program declares",
                hop.neighbor()
            ),
        ));
    }
    if neighbor.scope() != RowScope::Branch {
        return Err(Error::invalid(
            rule.name(),
            "an invariant follows relations into branch rows only; home and volatile rows never rewind with the branch it decides",
        ));
    }
    Ok(())
}

/// Whether `field` is kept in its own aspect rather than its row: a
/// counter or a secret.
fn kept_aside(field: &FieldDecl) -> bool {
    field.shape().is_secret() || field.shape().merge() == MergeLaw::DeltaSum
}

/// A branch entity's merge-additive total is one open Int, the only
/// counter the relational spine keeps.
fn check_counters(entity: &EntityDecl) -> Result<(), Error> {
    for field in entity.field_decls() {
        let shape = field.shape();
        let open_int = shape.kind() == ValueKind::Int && shape.policy() == FieldPolicy::Open;
        if shape.merge() == MergeLaw::DeltaSum && !open_int {
            return Err(Error::invalid(
                entity.name(),
                format!("field `{}` is a merge-additive total, which is an open Counter (DeltaSum<i64>)", field.name()),
            ));
        }
    }
    Ok(())
}

/// A unique key, or an owned row's key under its parent, discloses under
/// one policy: the strictest of its fields, so fields gated differently
/// never key a row together.
fn check_keys(entity: &EntityDecl) -> Result<(), Error> {
    let fields = entity.field_decls();
    let owned = entity
        .owner()
        .and_then(|owner| owner.key())
        .map(|key| vec![key]);
    let keys = (entity.unique_decls().iter())
        .map(|unique| unique.fields().collect::<Vec<_>>())
        .chain(owned);
    for key in keys {
        let policies = (key.iter())
            .filter_map(|field| fields.get(*field))
            .map(|field| field.shape().policy());
        if FieldPolicy::strictest(policies).is_none() {
            return Err(Error::invalid(
                entity.name(),
                "a key over fields gated differently (sensitive and a capability, or two capabilities) has no one disclosure",
            ));
        }
    }
    Ok(())
}

/// What an index derives discloses no more than its strictest source
/// field: no secret, nor fields gated differently, feed it. (A record's
/// index is declared here but not lowered yet; the host refuses it.)
fn check_index(catalog: &Catalog<'_>, index: &IndexDecl) -> Result<(), Error> {
    let fields = catalog.fields(index.name(), index.on())?;
    let sources = match index.kind() {
        IndexKind::GroupSum {
            owner,
            bucket,
            amount,
            ..
        } => {
            let entity = catalog.entity(index.name(), index.on())?;
            let reference = fields
                .get(usize::from(owner))
                .and_then(|f| f.shape().target());
            if entity.scope() != RowScope::Branch
                || !entity.disclosure_owner().is_some_and(|class| {
                    class.via() == usize::from(owner) && reference == Some(class.owner())
                })
            {
                return Err(Error::invalid(
                    index.name(),
                    "group owner must be the disclosed_with reference",
                ));
            }
            vec![owner, bucket, amount]
        }
        // Ordered and interval keys read the row itself, under each field's
        // own policy.
        IndexKind::Ordered { .. } | IndexKind::Interval { .. } => return Ok(()),
        IndexKind::Bm25 { fields: keys, .. } => keys.to_vec(),
        IndexKind::Postings { field, .. }
        | IndexKind::Spatial { field }
        | IndexKind::Each { field, .. } => vec![field],
    };
    let policies = (sources.iter())
        .filter_map(|field| fields.get(usize::from(*field)))
        .map(|field| field.shape().policy());
    match FieldPolicy::fed(policies) {
        Some(_) => Ok(()),
        None => Err(Error::invalid(
            index.name(),
            "a secret field, or fields gated differently, never feed an index",
        )),
    }
}

/// Lineage lives on the branch alongside the rows it names.
fn check_naming(catalog: &Catalog<'_>, scheme: &NamingSchemeDecl) -> Result<(), Error> {
    let NamedKind::Entity(entity) = scheme.kind() else {
        return Err(Error::invalid(
            scheme.name(),
            "only entity naming schemes are lowered yet; relation and group names are not",
        ));
    };
    let why = if catalog.entity(scheme.name(), entity)?.scope() != RowScope::Branch {
        "a naming scheme names branch entity rows"
    } else if scheme.split_posture() != LineagePosture::default()
        || scheme.merge_posture() != LineagePosture::default()
    {
        "lineage postures other than mint_new are not lowered yet"
    } else {
        return Ok(());
    };
    Err(Error::invalid(scheme.name(), why))
}

/// A home or volatile entity is stored whole and declares no uniqueness,
/// owner, exclusive group or index.
fn check_home_entity(entity: &EntityDecl) -> Result<(), Error> {
    let constrained = !entity.unique_decls().is_empty()
        || entity.owner().is_some()
        || !entity.one_of_decls().is_empty()
        || !entity.index_decls().is_empty();
    if constrained {
        return Err(Error::invalid(
            entity.name(),
            "a home or volatile entity declares no uniqueness, owner, one_of group or index",
        ));
    }
    whole_row(entity.name(), entity.field_decls())
}

/// A row stored whole holds no field kept in its own aspect.
fn whole_row(row: &'static str, fields: &[FieldDecl]) -> Result<(), Error> {
    match fields.iter().find(|field| kept_aside(field)) {
        Some(field) => Err(Error::invalid(
            row,
            format!(
                "field `{}` is a secret or a merge-additive total, which a record or home row cannot hold; keep it on a branch entity",
                field.name()
            ),
        )),
        None => Ok(()),
    }
}

/// A query compares, filters or orders only by fields its entity's row
/// holds.
fn check_query_reads(
    catalog: &Catalog<'_>,
    query: &QueryDecl,
    filter: Option<&RowFilter>,
) -> Result<(), Error> {
    let fields = catalog.entity(query.name(), query.from())?.field_decls();
    let read = (query.param_decls().iter().map(|p| p.field().index()))
        .chain(query.order_decls().iter().map(|o| o.field().index()))
        .chain(
            filter
                .map(RowFilter::reads)
                .unwrap_or_default()
                .iter()
                .copied(),
        );
    for index in read {
        if fields.get(index).is_some_and(kept_aside) {
            return Err(Error::invalid(
                query.name(),
                "a query reads a Counter or secret field, kept in its own aspect; read it per row instead",
            ));
        }
    }
    Ok(())
}

/// The policy a required producer's output discloses under: the strictest
/// field of the branch entities it may read (the only rows it settles
/// over). It is a pure function of what it reads, and no secret, nor fields
/// gated differently, feed it.
fn fed(catalog: &Catalog<'_>, producer: &ProducerDecl) -> Result<FieldPolicy, Error> {
    if producer.evaluation() != Evaluation::Fresh {
        return Err(Error::invalid(
            producer.name(),
            "a required producer is a pure function of what it reads; a history-dependent one is not lowered yet",
        ));
    }
    let entities = (producer.read_set().iter())
        .filter_map(|row| catalog.parts.entities.iter().find(|e| e.name() == *row))
        .filter(|entity| entity.scope() == RowScope::Branch);
    let policies = entities
        .flat_map(EntityDecl::field_decls)
        .map(|field| field.shape().policy());
    FieldPolicy::fed(policies).ok_or_else(|| {
        Error::invalid(
            producer.name(),
            "a secret field, or fields gated differently (sensitive and a capability, or two capabilities), never feed a produced output",
        )
    })
}
