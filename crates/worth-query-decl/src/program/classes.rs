//! Co-disclosure classes: an entity declared `disclosed_with` an owner is
//! seen by exactly the audiences that see its owner row. Assembly admits
//! a class only when the spine can hold it: both sides are branch rows,
//! the owner is in no class of its own, the child is not owned (an owned
//! row has its own placement), and the field naming the owner is a
//! required, single entity reference. At most one entity is the program's
//! principal entity, and it is a branch row placed on its own.

use worth_value::ValueKind;

use super::assemble::Catalog;
use crate::{EntityDecl, Error, RowScope};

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
    if owner.disclosure_owner().is_some() {
        return refuse("an owner is disclosed with no other entity; disclose the rows with the outermost owner");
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
