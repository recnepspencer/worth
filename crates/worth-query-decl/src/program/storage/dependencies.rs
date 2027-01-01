use super::*;

/// A query compares, filters or orders only by fields its entity's row
/// holds.
pub(super) fn check_query_reads(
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
pub(super) fn fed(
    catalog: &Catalog<'_>,
    producer: &ProducerDecl,
    outputs: &BTreeMap<&str, FieldPolicy>,
) -> Result<FieldPolicy, Error> {
    use crate::decl::Read;
    use crate::row::FieldId;
    let invalid = || Error::invalid(producer.name(), "undeclared or mismatched producer input");
    let relation_policy = |relation: &crate::decl::RelationDecl| {
        if !catalog.parts.relations.contains(relation) {
            return Err(invalid());
        }
        // Assembly admits at most one field binding a given relation.
        let link = catalog
            .entity(producer.name(), relation.from())?
            .field_decls()
            .iter()
            .find(|field| field.linked_relation() == Some(relation.name()))
            .map(|field| field.shape().policy());
        let payload = relation.field_decls().iter().map(|f| f.shape().policy());
        FieldPolicy::relation_source(payload, link).ok_or_else(invalid)
    };
    let mut selected = BTreeMap::new();
    let mut policies = Vec::new();
    for (read, included) in producer.sources() {
        if producer.rank().is_none()
            && matches!(
                read,
                Read::Earlier(_) | Read::ProbesEarlier(_) | Read::UsesEarlier(..)
            )
        {
            return Err(Error::invalid(
                producer.name(),
                "earlier inputs require rank and owner",
            ));
        }
        let mut field = |id: FieldId| -> Result<(), Error> {
            let row = catalog.entity(producer.name(), id.row())?;
            let entries = selected
                .entry(id.row())
                .or_insert_with(|| vec![(false, false); row.field_decls().len()]);
            let flags = entries.get_mut(id.index()).ok_or_else(invalid)?;
            if included {
                flags.1 = true;
            } else {
                flags.0 = true;
            }
            Ok(())
        };
        match read {
            Read::Field(f) | Read::Earlier(f) | Read::Evaluates(f) | Read::Departing(f) => {
                field(f)?
            }
            Read::Linked(link) => {
                // A public projection can still reveal a protected path.
                for edge in std::iter::once(link.relation()).chain(link.back()) {
                    policies.push(relation_policy(edge)?);
                }
                field(link.field())?;
            }
            Read::Rank(rank, owner) => {
                field(rank)?;
                field(owner)?;
            }
            Read::Uses(p, _) | Read::UsesEarlier(p, _) => {
                policies.push(*outputs.get(p.name()).ok_or_else(invalid)?)
            }
            Read::Probes(i) | Read::ProbesEarlier(i) => {
                if !catalog
                    .parts
                    .indexes
                    .iter()
                    .chain(catalog.parts.declared_indexes())
                    .any(|index| index == i)
                {
                    return Err(invalid());
                }
                let keys = match i.kind() {
                    IndexKind::Ordered { fields } | IndexKind::Bm25 { fields, .. } => {
                        fields.to_vec()
                    }
                    IndexKind::Interval { start, end } => vec![start, end],
                    IndexKind::Spatial { field, partition } => {
                        std::iter::once(field).chain(partition).collect()
                    }
                    IndexKind::Each { field, .. } | IndexKind::Postings { field, .. } => {
                        vec![field]
                    }
                };
                for key in keys {
                    field(FieldId::new(i.on(), key))?;
                }
            }
            Read::Outgoing(r) | Read::Incoming(r) | Read::Predecessor(r) | Read::Disputes(r) => {
                policies.push(relation_policy(r)?);
            }
            Read::Names(s) => {
                // Name and holder existence are open within their disclosure class.
                if !catalog.naming.contains(s) {
                    return Err(invalid());
                }
            }
            Read::Reaches(r) => {
                if !catalog.parts.reaches.contains(r) {
                    return Err(invalid());
                }
                for edge in r.along() {
                    policies.push(relation_policy(edge)?);
                }
            }
            Read::Reduces(d) => {
                if !d.co_disclosed() || !catalog.parts.reductions.contains(d) {
                    return Err(Error::invalid(producer.name(), "undeclared reduction"));
                }
                if producer
                    .subject_entity()
                    .is_some_and(|subject| !subject.shares_disclosure_class(d.row))
                {
                    return Err(Error::invalid(
                        producer.name(),
                        "reduction outside disclosure class",
                    ));
                }
                for &position in d.keys.iter().chain(d.order).chain(d.leaf) {
                    field(FieldId::new(d.row.name(), position))?;
                }
            }
            // An answer is never stored on a subject, and a settled producer
            // has no request to ask under.
            Read::Asks(_) | Read::Folds(_) | Read::Includes(_) => return Err(invalid()),
        }
    }
    for (name, positions) in selected {
        let fields = catalog.entity(producer.name(), name)?.field_decls();
        policies.extend(
            fields.iter().zip(positions).map(|(f, (direct, included))| {
                f.shape().policy().declared_source(direct, included)
            }),
        );
    }
    let emits = producer.emitted().next().is_some();
    let refusal = if emits {
        "emitted row existence requires open inputs"
    } else {
        "a secret field, or fields gated differently (sensitive and a capability, or two capabilities), never feed a produced output"
    };
    FieldPolicy::produced(policies, emits).ok_or_else(|| Error::invalid(producer.name(), refusal))
}
