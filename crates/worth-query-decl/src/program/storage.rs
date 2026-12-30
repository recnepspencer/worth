//! Storage and disclosure checks for declarations before host lowering.

use std::collections::BTreeMap;

use worth_authz::{FieldPolicy, RowFilter};
use worth_value::{MergeLaw, ValueKind};

use super::{
    assemble::Catalog,
    follows::{check_follows, RESHAPED},
    whole_rows::{check_home_entity, check_record_fields},
};
use crate::{
    EntityDecl, Error, Evaluation, FieldDecl, IndexDecl, IndexKind, NamingSchemeDecl, ProducerDecl,
    QueryDecl, RecordPlacement, RowScope, RuleDecl, RuleInput,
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
            RowScope::Home => check_home_entity(entity)?,
        }
    }
    for record in parts.records {
        check_record_fields(record.name(), record.placement(), record.field_decls())?;
        match record.placement() {
            RecordPlacement::Aspect { of } => {
                if catalog.entity(record.name(), of)?.scope() != RowScope::Branch {
                    return Err(Error::invalid(
                        record.name(),
                        "an aspect belongs to a branch entity; key a record by a home entity instead",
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
        let subject = catalog.entity(rule.name(), rule.entity())?;
        if subject.scope() != RowScope::Branch {
            return Err(Error::invalid(
                rule.name(),
                "an invariant is declared over a branch entity's rows",
            ));
        }
        if subject != rule.subject() {
            return Err(Error::invalid(rule.name(), RESHAPED));
        }
        check_changes(catalog, rule)?;
        check_follows(catalog, (rule.name(), rule.entity()), &rule.follows())?;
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
        let policy = fed(catalog, producer)?;
        if producer.emitted().next().is_some() && policy != FieldPolicy::Open {
            return Err(Error::invalid(
                producer.name(),
                "emitted row existence requires open inputs",
            ));
        }
        produced.insert(producer.name(), policy);
    }
    Ok(produced)
}

/// Every watch and keyed read must resolve to the exact branch declaration.
fn check_changes(catalog: &Catalog<'_>, rule: &RuleDecl) -> Result<(), Error> {
    let (RuleInput::Changes { watch, reads, .. } | RuleInput::BoundChanges { watch, reads }) =
        rule.input()
    else {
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

/// Whether `field` is kept in its own aspect rather than its row: a
/// counter or a secret.
pub(super) fn kept_aside(field: &FieldDecl) -> bool {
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
/// field: no secret, nor fields gated differently, feed it.
fn check_index(catalog: &Catalog<'_>, index: &IndexDecl) -> Result<(), Error> {
    let fields = catalog.indexed(index)?.field_decls();
    let sources = match index.kind() {
        // Group sums require open fields at validation.

        // Ordered and interval keys read the row itself, under each field's
        // own policy.
        IndexKind::Ordered { .. } | IndexKind::Interval { .. } => return Ok(()),
        IndexKind::Bm25 { fields: keys, .. } => keys.to_vec(),
        IndexKind::Spatial { field, partition } => {
            std::iter::once(field).chain(partition).collect()
        }
        IndexKind::Postings { field, .. } | IndexKind::Each { field, .. } => vec![field],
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
    if catalog.entity(scheme.name(), scheme.entity())?.scope() != RowScope::Branch {
        return Err(Error::invalid(
            scheme.name(),
            "a naming scheme names branch entity rows",
        ));
    }
    Ok(())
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

/// The strictest common policy of the branch fields a producer can read.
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
    let leaves = producer.reduction_inputs().iter().flat_map(|d| {
        d.leaf
            .iter()
            .filter_map(|&p| d.row.field_decls().get(usize::from(p)))
            .map(|f| f.shape().policy())
    });
    FieldPolicy::fed(policies.chain(leaves)).ok_or_else(|| {
        Error::invalid(
            producer.name(),
            "a secret field, or fields gated differently (sensitive and a capability, or two capabilities), never feed a produced output",
        )
    })
}

impl Catalog<'_> {
    /// The physical row an index can address.
    pub(super) fn indexed(&self, index: &IndexDecl) -> Result<&EntityDecl, Error> {
        let name = index.on();
        if let Some(entity) = self.entities.get(name) {
            return Ok(entity);
        }
        if let Some(row) = self.parts.settled.iter().find(|row| row.name() == name) {
            return Ok(row.layout());
        }
        if self.parts.records.iter().any(|r| r.name() == name) {
            return Err(Error::invalid(
                index.name(),
                "indexes require entity rows. Index an entity instead of a record.",
            ));
        }
        Err(Error::Undeclared {
            by: index.name().to_owned(),
            missing: name.to_owned(),
            list: "entities or settled rows",
        })
    }
}
