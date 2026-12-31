//! Co-disclosure classes: an entity declared `disclosed_with` an owner is
//! seen by exactly the audiences that see its owner row. Assembly admits
//! a class only when the spine can hold it: both sides are branch rows,
//! the ownership chain is acyclic, the child is not owned (an owned
//! row has its own placement), and the field naming the owner is a
//! required, single entity reference. At most one entity is the program's
//! principal entity, and it is a branch row placed on its own.

use worth_value::ValueKind;

use super::assemble::Catalog;
use crate::{decl::EntityDecl, decl::RowScope, Error};

impl Catalog<'_> {
    /// A class includes its owner and every row disclosed with that owner.
    pub(super) fn in_disclosure_class(&self, entity: &EntityDecl) -> bool {
        entity.disclosure_owner().is_some()
            || self.parts.entities.iter().any(|child| {
                child
                    .disclosure_owner()
                    .is_some_and(|class| class.owner() == entity.name())
            })
    }
}

pub(super) fn check_classes(catalog: &Catalog<'_>) -> Result<(), Error> {
    let entities = catalog.parts.entities;
    entities
        .iter()
        .try_for_each(|entity| check_class(catalog, entity))?;
    let mut principals = entities.iter().filter(|entity| entity.is_principal());
    if let (Some(principal), second) = (principals.next(), principals.next()) {
        if let Some(second) = second {
            return Err(Error::invalid(
                second.name(),
                "a program declares at most one principal entity",
            ));
        }
        check_principal(catalog, principal)?;
    }
    Ok(())
}

/// A principal entity is a branch row placed on its own: never owned,
/// and in no co-disclosure class, so a principal's row is placed under
/// exactly the id the home registered it as.
fn check_principal(catalog: &Catalog<'_>, principal: &EntityDecl) -> Result<(), Error> {
    if principal.scope() != RowScope::Branch
        || principal.owner().is_some()
        || catalog.in_disclosure_class(principal)
    {
        return Err(Error::invalid(
            principal.name(),
            "a principal entity is a branch row of its own: not owned, and in no co-disclosure class",
        ));
    }
    Ok(())
}

// Ownership and co-disclosure have different placement rules, but both
// carry a declared freeze. Assembly checks the combined path for cycles.
fn parent_of(entity: &EntityDecl) -> Option<&'static str> {
    entity
        .disclosure_owner()
        .map(|c| c.owner())
        .or_else(|| entity.owner().map(|o| o.parent()))
}

fn check_class(catalog: &Catalog<'_>, entity: &EntityDecl) -> Result<(), Error> {
    if entity.is_witnessed()
        && (entity.scope() != RowScope::Branch
            || entity.is_principal()
            || entity.owner().is_some()
            || entity.disclosure_owner().is_some())
    {
        return Err(Error::invalid(
            entity.name(),
            "witnessed rows are independent branch entities",
        ));
    }
    if let Some((index, _)) = entity.frozen_when()? {
        let authored = entity.field_decls().get(index).is_some_and(|f| {
            !f.is_derived() && f.shape().policy() == worth_authz::FieldPolicy::Open
        });
        if entity.scope() != RowScope::Branch
            || entity.disclosure_owner().is_some()
            || entity.owner().is_some()
            || entity.is_witnessed()
            || entity.is_principal()
            || !authored
        {
            return Err(Error::invalid(
                entity.name(),
                "frozen_when requires an open authored state field on a branch class root",
            ));
        }
    }
    let Some(class) = entity.disclosure_owner() else {
        return Ok(());
    };
    let refuse = |reason: &str| Err(Error::invalid(entity.name(), reason));
    let owner = catalog.entity(entity.name(), class.owner())?;
    if owner.table() != class.table() || owner.name() == entity.name() {
        return refuse("a row is disclosed with another declared entity's rows");
    }
    if owner.scope() != RowScope::Branch || entity.scope() != RowScope::Branch {
        return refuse("a co-disclosure class joins branch entities");
    }
    let mut ancestor = owner;
    let mut seen = std::collections::BTreeSet::from([entity.table()]);
    while let Some(parent) = parent_of(ancestor) {
        if !seen.insert(ancestor.table()) {
            return refuse("co-disclosure ownership forms a cycle");
        }
        ancestor = catalog.entity(entity.name(), parent)?;
    }
    if entity.owner().is_some() {
        return refuse(
            "an owned row is placed under its parent; it cannot also be disclosed with an owner",
        );
    }
    let via = entity.field_decls().get(class.via());
    let shape = via.map(|field| field.shape());
    let single = via.is_some_and(|field| field.members().is_none());
    if !shape.is_some_and(|shape| shape.kind() == ValueKind::Entity && !shape.is_optional())
        || !single
    {
        return refuse("the field naming the owner is a required `EntityRef` to it");
    }
    Ok(())
}

impl crate::ProgramDecl {
    /// Print the declared tables and directed relations affected by the
    /// root's freeze, including the incoming links that remain writable.
    pub fn frozen_members<E: crate::decl::WorthEntity>(&self) -> Result<String, Error> {
        let root = &E::ENTITY;
        if self.entity(root.name()) != Some(root) || root.frozen_when()?.is_none() {
            return Err(Error::invalid(
                root.name(),
                "expected a registered frozen_when root",
            ));
        }
        let parts = self.parts();
        let emitted: std::collections::BTreeSet<_> = parts
            .producers
            .iter()
            .flat_map(crate::decl::ProducerDecl::emitted)
            .collect();
        let mut tables = std::collections::BTreeSet::new();
        for entity in parts.entities {
            if emitted.contains(entity.name()) {
                continue;
            }
            let mut ancestor = entity;
            while let Some(parent) = parent_of(ancestor) {
                ancestor = self
                    .entity(parent)
                    .ok_or_else(|| Error::invalid(entity.name(), "missing class owner"))?;
            }
            if ancestor == root {
                tables.insert(entity.name());
            }
        }
        let mut outgoing = Vec::new();
        let mut incoming = Vec::new();
        for relation in parts.relations {
            if emitted.contains(relation.name()) {
                continue;
            }
            if tables.contains(relation.from()) {
                outgoing.push(relation.name());
            } else if tables.contains(relation.to()) {
                incoming.push(relation.name());
            }
        }
        outgoing.sort_unstable();
        incoming.sort_unstable();
        Ok(format!("Frozen tables: {}\nFrozen outgoing relations: {}\nWritable incoming relations (where used): {}",
            tables.into_iter().collect::<Vec<_>>().join(", "), outgoing.join(", "), incoming.join(", ")))
    }
}
