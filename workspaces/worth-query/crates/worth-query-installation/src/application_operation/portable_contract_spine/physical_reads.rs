//! Compile exact atomic targets to installed physical read descriptions.
use super::*;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) fn compile_reads(
    schema: &str,
    native_contracts: &[WorthQueryPortableNativeAspectContractRecord],
    reads: Vec<ApplicationOperationDecisionReadTarget>,
) -> SpineResult<Vec<WorthQueryPortableOperationGraphReadScope>> {
    let mut entities = BTreeSet::new();
    let mut projections = BTreeMap::<(String, String), BTreeSet<String>>::new();
    let mut relations = BTreeSet::new();
    let mut relation_fields = BTreeSet::new();
    for read in reads {
        match read {
            // The Parent and its Source admit their own reads. The operation's
            // physical projection declarations are checked independently.
            ApplicationOperationDecisionReadTarget::ManagedIndex { .. }
            | ApplicationOperationDecisionReadTarget::SharedOwnerManagedIndex { .. } => {}
            ApplicationOperationDecisionReadTarget::Entity { entity } => {
                entities.insert(entity);
            }
            ApplicationOperationDecisionReadTarget::Field {
                entity,
                aspect,
                field,
            } => {
                projections
                    .entry((entity, aspect))
                    .or_default()
                    .insert(field);
            }
            ApplicationOperationDecisionReadTarget::Relation { relation, from, to } => {
                relations.insert((relation, from, to));
            }
            ApplicationOperationDecisionReadTarget::RelationField {
                relation,
                from,
                to,
                aspect,
                field,
            } => {
                let native =
                    native_relation_contract(native_contracts, schema, &relation, &aspect)?;
                if native.field(&field).is_none() {
                    return Err(
                        WorthQueryPortableOperationContractSpineDenialKind::MissingNativeField,
                    );
                }
                relation_fields.insert((relation, from, to, aspect, field));
            }
        }
    }
    let mut scopes = Vec::with_capacity(entities.len() + projections.len() + relations.len());
    scopes.extend(entities.into_iter().map(|entity| {
        WorthQueryPortableOperationGraphReadScope::Entity {
            schema: schema.to_owned(),
            entity,
        }
    }));
    for ((entity, aspect), fields) in projections {
        let native = native_contract(native_contracts, schema, &entity, &aspect)?;
        let fields = fields
            .into_iter()
            .map(|field| {
                native
                    .field(&field)
                    .cloned()
                    .ok_or(WorthQueryPortableOperationContractSpineDenialKind::MissingNativeField)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mask = projection_mask::compile(native, &fields)?;
        scopes.push(
            WorthQueryPortableOperationGraphReadScope::NativeProjection {
                schema: schema.to_owned(),
                entity,
                aspect: native.aspect().clone(),
                contract: native.contract().clone(),
                mask,
            },
        );
    }
    scopes.extend(relations.into_iter().map(|(relation, from, to)| {
        WorthQueryPortableOperationGraphReadScope::Relation {
            schema: schema.to_owned(),
            relation,
            from,
            to,
        }
    }));
    scopes.extend(
        relation_fields
            .into_iter()
            .map(|(relation, from, to, aspect, field)| {
                WorthQueryPortableOperationGraphReadScope::RelationField {
                    schema: schema.to_owned(),
                    relation,
                    from,
                    to,
                    aspect,
                    field,
                }
            }),
    );
    Ok(scopes)
}
