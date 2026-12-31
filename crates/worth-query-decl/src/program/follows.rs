//! The paths a rule or a gate reads along, checked against the program's
//! own relations and entities.

use super::assemble::Catalog;
use crate::invariant::BranchGateDecl;
use crate::invariant::EdgeDirection;
use crate::{
    decl::RowScope, invariant::FollowDecl, invariant::FollowHop, invariant::MAX_FOLLOW_HOPS,
    row::FieldDecl, Error,
};

pub(super) const RESHAPED: &str =
    "the rule reads an entity declared otherwise than the program declares it";

/// Each path a rule follows takes 1 to [`MAX_FOLLOW_HOPS`] hops, each
/// along a relation the program declares that joins the entity the path
/// stands on to the next the way it is followed, into branch rows of the
/// table the program declares; and no path is followed twice. A rule never
/// reads along an edge the spine does not store, nor into home
/// rows.
pub(super) fn check_follows(
    catalog: &Catalog<'_>,
    (name, entity): (&'static str, &'static str),
    follows: &[FollowDecl],
) -> Result<(), Error> {
    let mut followed = Vec::new();
    for follow in follows {
        if !(1..=MAX_FOLLOW_HOPS).contains(&follow.depth()) {
            return Err(Error::invalid(
                name,
                format!("a followed path takes 1 to {MAX_FOLLOW_HOPS} hops; this one takes more"),
            ));
        }
        let mut from = entity;
        for hop in follow.hops() {
            check_hop(catalog, name, (from, hop))?;
            from = hop.neighbor();
        }
        let key: Vec<_> = (follow.hops())
            .map(|hop| (hop.relation(), hop.direction()))
            .collect();
        if followed.contains(&key) {
            return Err(Error::invalid(
                name,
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
    name: &'static str,
    (from, hop): (&'static str, FollowHop),
) -> Result<(), Error> {
    let relation = (catalog.parts.relations.iter())
        .find(|relation| relation.name() == hop.relation())
        .ok_or_else(|| Error::Undeclared {
            by: name.to_owned(),
            missing: hop.relation().to_owned(),
            list: "relations",
        })?;
    let joins = match hop.direction() {
        EdgeDirection::Out => (relation.from(), relation.to()),
        EdgeDirection::Both => return Err(Error::invalid(name, "a follow takes one direction")),
        EdgeDirection::In => (relation.to(), relation.from()),
    };
    if joins != (from, hop.neighbor()) {
        return Err(Error::invalid(
            name,
            format!(
                "relation `{}` does not join `{from}` to `{}` the way the rule follows it",
                relation.name(),
                hop.neighbor()
            ),
        ));
    }
    let neighbor = catalog.entity(name, hop.neighbor())?;
    if neighbor != hop.reaches() {
        return Err(Error::invalid(name, RESHAPED));
    }
    if neighbor.scope() != RowScope::Branch {
        return Err(Error::invalid(
            name,
            "an invariant follows relations into branch rows only; home rows never rewind with the branch it decides",
        ));
    }
    Ok(())
}

/// A gate follows as a rule does, into rows it may not own. Its verdict
/// reaches whoever moves the ref, so a path ends in an entity with a
/// public projection to read, along links that entity or the gate's own
/// holds: a link of a row between them is released by neither.
pub(super) fn check_gate(catalog: &Catalog<'_>, gate: &BranchGateDecl) -> Result<(), Error> {
    let (name, follows) = (gate.name(), gate.follows());
    let Some(subject) = gate.subject() else {
        return Ok(());
    };
    check_follows(catalog, (name, subject.name()), &follows)?;
    for follow in &follows {
        let end = catalog.entity(name, follow.neighbor())?;
        if !(end.field_decls().iter()).any(FieldDecl::is_public_projection) {
            return Err(Error::invalid(
                name,
                format!(
                    "a gate reads only public projections of a followed row; `{}` declares none",
                    end.name()
                ),
            ));
        }
        for (at, hop) in follow.hops().enumerate() {
            let holder = match hop.direction() {
                EdgeDirection::Out => at,
                EdgeDirection::Both | EdgeDirection::In => at + 1,
            };
            if holder != 0 && holder != follow.depth() {
                return Err(Error::invalid(
                    name,
                    format!(
                        "a gate follows only links its own row or the projected row holds; `{}` belongs to a row between them",
                        hop.relation()
                    ),
                ));
            }
        }
    }
    Ok(())
}
