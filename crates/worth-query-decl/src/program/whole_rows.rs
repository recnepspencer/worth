//! Rows stored whole, outside every branch: home entities and keyed
//! records. Each is read and written whole, so it holds no
//! field the branch spine keeps in its own aspect, except that a durable
//! home record may seal a secret outside its key.

use worth_value::MergeLaw;

use super::storage::kept_aside;
use crate::{decl::EntityDecl, decl::RecordPlacement, decl::RowScope, row::FieldDecl, Error};

/// A home entity is stored whole and declares no uniqueness,
/// owner, exclusive group or index.
pub(super) fn check_home_entity(entity: &EntityDecl) -> Result<(), Error> {
    let constrained = !entity.unique_decls().is_empty()
        || entity.owner().is_some()
        || !entity.one_of_decls().is_empty()
        || !entity.index_decls().is_empty();
    if constrained {
        return Err(Error::invalid(
            entity.name(),
            "a home entity declares no uniqueness, owner, one_of group or index",
        ));
    }
    whole_row(entity.name(), entity.field_decls())
}

/// A durable keyed home record is stored whole, yet may seal a secret,
/// which discloses only to a reader who may reveal it; the record key
/// law keeps a secret out of its key. Every other record holds no field
/// kept aside, and none holds a merge-additive total.
pub(super) fn check_record_fields(
    name: &'static str,
    at: RecordPlacement,
    fields: &[FieldDecl],
) -> Result<(), Error> {
    if !matches!(
        at,
        RecordPlacement::Keyed {
            scope: RowScope::Home,
            ..
        }
    ) {
        return whole_row(name, fields);
    }
    match fields
        .iter()
        .find(|field| field.shape().merge() == MergeLaw::DeltaSum)
    {
        Some(field) => Err(Error::invalid(
            name,
            format!(
                "field `{}` is a merge-additive total, which a home record cannot hold",
                field.name()
            ),
        )),
        None => Ok(()),
    }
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
