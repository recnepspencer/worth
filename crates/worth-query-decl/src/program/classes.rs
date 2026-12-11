//! Co-disclosure classes: an entity declared `disclosed_with` an owner is
//! seen by exactly the audiences that see its owner row. Assembly admits
//! a class only when the spine can hold it: both sides are branch rows,
//! the owner is in no class of its own, the child is not owned (an owned
//! row has its own placement), and the field naming the owner is a
//! required, single entity reference.

use worth_value::ValueKind;

use super::assemble::Catalog;
use crate::{EntityDecl, Error, RowScope};

pub(super) fn check_classes(catalog: &Catalog<'_>) -> Result<(), Error> {
    catalog
        .parts
        .entities
        .iter()
        .try_for_each(|entity| check_class(catalog, entity))
}

fn check_class(catalog: &Catalog<'_>, entity: &EntityDecl) -> Result<(), Error> {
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
