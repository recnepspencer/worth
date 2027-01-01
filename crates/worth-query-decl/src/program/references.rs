//! Reference posture is checked for every persisted field, including edge payloads.
use super::assemble::Catalog;
use crate::{
    decl::{ComponentDecl, ComponentJoin, GroupDecl, Read, RowScope},
    invariant::ReferenceScope,
    kernel::{weak_input, WeakInput},
    row::Posture,
    Error,
};
use std::collections::BTreeSet;
use worth_value::GraphLaw;
use worth_value::References;
use worth_value::{DeleteRule, ValueKind};

pub(super) type ProducerRefs = BTreeSet<(&'static str, usize)>;

pub(super) fn check(catalog: &Catalog<'_>) -> Result<ProducerRefs, Error> {
    let (inputs, keys) = check_inputs(catalog)?;
    let mut producer_refs = ProducerRefs::new();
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
                    || field.is_computed()
                    || field.members().is_some())
            {
                return Err(invalid(
                    "a public projection requires an open authored entity field",
                ));
            }
            let slot = (row, index);
            match weak_input(
                matches!(field.posture, Posture::Weak(_)),
                inputs.contains(&slot),
                keys.contains(&slot),
                shape.kind() == ValueKind::Entity,
            ) {
                WeakInput::Unused => {}
                WeakInput::Guard => {
                    producer_refs.insert(slot);
                }
                WeakInput::Opaque => {
                    return Err(invalid(
                        "a required producer can read a weak_ref only as a scalar entity reference",
                    ))
                }
            }
            let content = field.references();
            let valid = match (via == Some(index), field.posture) {
                (true, Posture::Inferred) => {
                    shape.target() == entity.and_then(|e| e.disclosure_owner()).map(|o| o.owner())
                }

                (false, Posture::Inferred) => {
                    content == References::None
                        && shape.target().is_none()
                        && field.identity()
                            != <crate::NameStanding as crate::field::FieldType>::IDENTITY
                }
                (false, Posture::Named(standing, scheme, policy, within)) => {
                    if !entity.is_some_and(|e| catalog.in_disclosure_class(e)) {
                        return Err(invalid("named reference requires a disclosure class"));
                    }
                    let mut gates = catalog
                        .parts
                        .policies
                        .iter()
                        .flat_map(|p| p.gates())
                        .filter(|g| {
                            g.subject().is_none() && g.reference != ReferenceScope::AllFollows
                        });
                    match policy {
                        crate::row::OnBroken::Ask
                            if !gates.any(|g| g.reference == ReferenceScope::Named) =>
                        {
                            return Err(invalid("on_broken = ask requires a reference gate"))
                        }
                        crate::row::OnBroken::Block(name) if !gates.any(|g| g.name() == name) => {
                            return Err(invalid("block requires the declared reference gate"))
                        }
                        crate::row::OnBroken::Clear if !shape.is_optional() => {
                            return Err(invalid("clear requires an optional pick"))
                        }
                        crate::row::OnBroken::Ask
                        | crate::row::OnBroken::Block(_)
                        | crate::row::OnBroken::Clear => {}
                    }
                    let named = catalog.entity(row, scheme.entity())?;
                    let owner = named.disclosure_owner().map_or(named.name(), |d| d.owner());
                    if let Some(at) = within {
                        if !fields.get(at).is_some_and(|link| {
                            link.linked_relation().is_some()
                                && !link.shape().is_optional()
                                && link.shape().target() == Some(owner)
                                && link.shape().policy() == worth_authz::FieldPolicy::Open
                        }) || !named.field_decls().iter().any(|field| {
                            field.is_public_projection() && !field.shape().is_optional()
                        }) {
                            return Err(invalid("within requires a bound target-owner link and a public projection on the named entity"));
                        }
                    } else if entity.map(|e| e.disclosure_owner().map_or(e.name(), |d| d.owner()))
                        != Some(owner)
                    {
                        return Err(invalid("a foreign name requires within = owner_link"));
                    }
                    let output = fields
                        .get(standing)
                        .ok_or_else(|| invalid("missing standing"))?;
                    entity.is_some_and(|e| e.scope() == RowScope::Branch)
                        && shape.kind() == ValueKind::Name
                        && shape.is_optional() == output.shape().is_optional()
                        && !field.is_derived()
                        && output.standing_source() == Some(index)
                        && output.identity()
                            == if shape.is_optional() {
                                <Option<crate::NameStanding> as crate::field::FieldType>::IDENTITY
                            } else {
                                <crate::NameStanding as crate::field::FieldType>::IDENTITY
                            }
                        && catalog.naming.contains(scheme)
                        && worth_authz::FieldPolicy::fed([shape.policy(), output.shape().policy()])
                            == Some(output.shape().policy())
                }
                (false, Posture::Standing(source)) => field.derivation().is_none()
                    && fields.get(source).is_some_and(
                        |input| matches!(input.posture, Posture::Named(slot, ..) if slot == index),
                    ),
                (false, Posture::Weak(reason)) => {
                    content != References::None
                        && !field.contains_name()
                        && shape.kind() != ValueKind::Name
                        && !reason.trim().is_empty()
                }
                // A ranked child can bind its immutable owner column to the
                // very same edge used for topological membership.
                (owner, Posture::Link(name, id, target)) => {
                    let relation = catalog
                        .parts
                        .relations
                        .iter()
                        .find(|r| r.name() == name)
                        .ok_or_else(|| invalid("link requires a registered relation"))?;
                    (!owner
                        || catalog
                            .parts
                            .topological_ranks
                            .iter()
                            .any(|rank| rank.owner() == relation && rank.rank_field().row() == row))
                        && field.target_type == Some(target)
                        && relation.binding().is_some_and(|(registered, from, to)| {
                            registered == id
                                && entity == Some(from)
                                && catalog.entities.get(relation.to()) == Some(&to)
                                && from.scope() == RowScope::Branch
                                && to.scope() == RowScope::Branch
                        })
                        && (!entity.is_some_and(|e| e.is_structural())
                            || relation.on_delete() == DeleteRule::Block)
                        && admits_link(field, relation)
                        && bound.insert(name)
                }
                (true, _) => false,
            };
            if !valid {
                return Err(invalid("expected a single directed max_out = 1 link with block or cascade, a disclosure owner, a named field with its standing and registered scheme, or a justified weak_ref"));
            }
        }
    }
    Ok(producer_refs)
}

fn admits_link(field: &crate::row::FieldDecl, relation: &crate::decl::RelationDecl) -> bool {
    field.shape().kind() == ValueKind::Entity
        && field.shape().target() == Some(relation.to())
        && field.references() == References::Entities
        && !field.is_derived()
        && relation.single_target()
        && !relation.has(GraphLaw::Owned)
        && relation.on_delete() != DeleteRule::Detach
}

/// Include authored inputs that determine the subject even when the callback
/// never reads them. Group keys and component links are separate from the
/// flattened manifest. Witnessed paths and pairs have their own disclosure contract.
fn check_inputs(catalog: &Catalog<'_>) -> Result<(ProducerRefs, ProducerRefs), Error> {
    let parts = catalog.parts;
    let mut fields = ProducerRefs::new();
    let mut keys = ProducerRefs::new();
    for producer in parts.producers {
        let inputs = producer.inputs();
        if let Some(subject) = producer.subject_entity() {
            if let Some(&GroupDecl {
                name: _,
                owner: _,
                fields: positions,
                components,
            }) = producer.group
            {
                keys.extend(
                    positions
                        .iter()
                        .map(|&pos| (subject.name(), usize::from(pos))),
                );
                if let Some(ComponentDecl {
                    prescribed: _,
                    joins,
                }) = components
                {
                    for &join in joins {
                        match join {
                            // Relation endpoints are admitted by the graph write.
                            ComponentJoin::Relation(_) => {}
                            ComponentJoin::Link {
                                row,
                                from,
                                to,
                                participates: _,
                            } => {
                                keys.extend([from, to].map(|pos| (row.name(), usize::from(pos))));
                            }
                        }
                    }
                }
            }
            for read in inputs.manifest {
                let id = match read {
                    Read::Field(id) | Read::Earlier(id) | Read::Departing(id) => id,
                    Read::Linked(link) => link.field(),
                    Read::Rank(_, owner) => owner,
                    Read::Reduces(reduction) => {
                        fields.extend(
                            reduction
                                .leaf
                                .iter()
                                .map(|&pos| (reduction.row.name(), usize::from(pos))),
                        );
                        continue;
                    }
                    // These reads add no authored reference slots. Membership
                    // inputs are classified above and ProducerDecl::inputs
                    // has already expanded included sets.
                    Read::Outgoing(_)
                    | Read::Incoming(_)
                    | Read::Predecessor(_)
                    | Read::Disputes(_)
                    | Read::Reaches(_)
                    | Read::Names(_)
                    | Read::Probes(_)
                    | Read::ProbesEarlier(_)
                    | Read::Uses(..)
                    | Read::UsesEarlier(..)
                    | Read::Evaluates(_)
                    | Read::Asks(_)
                    | Read::Folds(_)
                    | Read::Includes(_) => continue,
                };
                fields.insert((id.row(), id.index()));
            }
        }
        for input in &inputs.linked {
            let (out, field) = (input.relation(), input.field());
            let mut single = out.single_target() && inputs.rows.contains(&out.from());
            for link in std::iter::once(out).chain(input.back()) {
                let from = catalog.entity(producer.name(), link.from())?;
                let to = catalog.entity(producer.name(), link.to())?;
                single &= parts.relations.contains(link)
                    && (link.binding()).is_some_and(|(_, a, b)| a == from && b == to);
            }
            if let Some(back) = input.back() {
                single &= back.single_source() && back.to() == out.to();
            }
            let end = catalog.entity(producer.name(), input.end())?;
            if let Some(child) = input.keyed_child() {
                single &= child == end
                    && child
                        .disclosure_owner()
                        .is_some_and(|owner| owner.owner() == out.to());
            }
            let read = (field.row() == end.name())
                .then(|| end.field_decls().get(field.index()))
                .flatten();
            let Some(read) = read.filter(|_| producer.is_required() && single) else {
                return Err(Error::invalid(
                    producer.name(),
                    "linked input needs registered single links and a field of the row they reach",
                ));
            };
            if !read.is_public_projection() {
                return Err(Error::invalid(
                    producer.name(),
                    format!(
                        "linked input `{}.{}` is not declared `public_projection`; its owner alone decides what other audiences learn",
                        end.name(),
                        read.name()
                    ),
                ));
            }
        }
    }
    Ok((fields, keys))
}
