//! Reference posture is checked for every persisted field, including edge payloads.
use super::assemble::Catalog;
use crate::{row::Posture, Error, GraphLaw, References, RowScope};
use std::collections::BTreeSet;
use worth_value::{DeleteRule, ValueKind};

pub(super) fn check(catalog: &Catalog<'_>) -> Result<(), Error> {
    check_inputs(catalog)?;
    let mut bound = BTreeSet::new();
    for (&row, &fields) in &catalog.rows {
        let entity = catalog.entities.get(row).copied();
        let via = entity.and_then(|e| e.disclosure_owner()).map(|o| o.via());
        for (index, field) in fields.iter().enumerate() {
            let shape = field.shape();
            let invalid =
                |why: &str| Error::invalid(row, format!("field `{}`: {why}", field.name()));
            if field.is_public_projection()
                && (entity.is_none()
                    || shape.policy() != worth_authz::FieldPolicy::Open
                    || field.derivation().is_some()
                    || field.formula().is_some()
                    || field.members().is_some())
            {
                return Err(invalid(
                    "a public projection requires an open authored entity field",
                ));
            }
            let content = field.references();
            let valid = match (via == Some(index), field.posture) {
                (true, Posture::Inferred) => {
                    shape.target() == entity.and_then(|e| e.disclosure_owner()).map(|o| o.owner())
                }
                (true, _) => false,
                (false, Posture::Inferred) => {
                    content == References::None && shape.target().is_none()
                }
                (false, Posture::Weak(reason)) => {
                    content != References::None && !reason.trim().is_empty()
                }
                (false, Posture::NoRefs) => {
                    content == References::Unknown && shape.target().is_none()
                }
                (false, Posture::Link(name, id, target)) => {
                    let relation = catalog
                        .parts
                        .relations
                        .iter()
                        .find(|r| r.name() == name)
                        .ok_or_else(|| invalid("link requires a registered relation"))?;
                    field.target_type == Some(target)
                        && relation.binding().is_some_and(|(registered, from, to)| {
                            registered == id
                                && entity == Some(from)
                                && catalog.entities.get(relation.to()) == Some(&to)
                                && from.scope() == RowScope::Branch
                                && to.scope() == RowScope::Branch
                        })
                        && admits_link(field, relation)
                        && bound.insert(name)
                }
            };
            if !valid {
                return Err(invalid("expected a single directed max_out = 1 link with block or cascade, a disclosure owner, a justified weak_ref, or no_refs for opaque data"));
            }
        }
    }
    Ok(())
}

fn admits_link(field: &crate::FieldDecl, relation: &crate::RelationDecl) -> bool {
    field.shape().kind() == ValueKind::Entity
        && field.shape().target() == Some(relation.to())
        && field.references() == References::Present
        && field.derivation().is_none()
        && relation.single_target()
        && !relation.has(GraphLaw::Owned)
        && relation.on_delete() != DeleteRule::Detach
}

fn check_inputs(catalog: &Catalog<'_>) -> Result<(), Error> {
    let parts = catalog.parts;
    for producer in parts.producers {
        for (r, field) in producer.linked_inputs() {
            let from = catalog.entity(producer.name(), r.from())?;
            let to = catalog.entity(producer.name(), r.to())?;
            if !producer.is_required()
                || !producer.read_set().contains(&r.from())
                || !parts.relations.contains(r)
                || !r.binding().is_some_and(|(_, a, b)| a == from && b == to)
                || field.row() != to.name()
                || to.field_decls().get(field.index()).is_none()
                || !r.single_target()
            {
                return Err(Error::invalid(
                    producer.name(),
                    "linked input needs a registered single-target relation and target field",
                ));
            }
        }
    }
    Ok(())
}
