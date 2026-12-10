//! Records and home-wide rows lowered. An aspect record is one more aspect
//! on its entity's table, exclusive with the other members of its `one_of`
//! group. A keyed record, and an entity declared `home` or `volatile`,
//! lives outside every branch: a durable home record that never forks or
//! rewinds, or a volatile observation that never reaches the log. Such a
//! row is read and written whole, so its fields are open or sensitive; a
//! secret or merge-additive field is refused at lowering.

use std::collections::BTreeMap;

use worth_authz::FieldPolicy;
use worth_id::{SchemaAspectId, TableId};
use worth_query_decl::{EntityDecl, FieldDecl, MergeLaw, RecordDecl, RecordPlacement, RowScope};
use worth_relational::{AspectDecl, SchemaBuilder};
use worth_value::{encode_column, Value};

use super::ids::{aspect_id, empty_slot, holds};
use super::EntityLayout;
use crate::Error;

/// An aspect record: its own aspect on its entity's rows.
#[derive(Clone, Debug)]
pub(crate) struct AspectLayout {
    pub(crate) aspect: SchemaAspectId,
    pub(crate) fields: &'static [FieldDecl],
}

/// A row outside every branch: a keyed record, or a home or volatile
/// entity.
#[derive(Clone, Debug)]
pub(crate) struct HomeLayout {
    pub(crate) name: &'static str,
    pub(crate) scope: RowScope,
    pub(crate) fields: &'static [FieldDecl],
    /// The key fields of a keyed record; an entity is keyed by its id.
    pub(crate) key: Option<&'static [u16]>,
    pub(crate) table: TableId,
}

/// Every record and home-wide row of a program.
#[derive(Default)]
pub(super) struct Records {
    pub(super) aspects: BTreeMap<&'static str, AspectLayout>,
    pub(super) homes: BTreeMap<&'static str, HomeLayout>,
}

/// The disclosure policy of each field a record or home row stores whole.
fn whole_row(name: &'static str, fields: &[FieldDecl]) -> Result<Vec<FieldPolicy>, Error> {
    (fields.iter())
        .map(|field| match (field.shape().policy(), field.shape().merge()) {
            (FieldPolicy::Secret, _) => Err(Error::unsupported(
                name,
                "a record or home row stores no secret field; keep the secret on a branch entity",
            )),
            (_, MergeLaw::DeltaSum) => Err(Error::unsupported(
                name,
                "a record or home row holds no merge-additive total; keep the counter on a branch entity",
            )),
            (policy, _) => Ok(policy),
        })
        .collect()
}

impl HomeLayout {
    /// A home or volatile entity, which declares no uniqueness, owner,
    /// exclusive group or index.
    pub(super) fn entity(decl: &EntityDecl) -> Result<Self, Error> {
        let constrained = !decl.unique_decls().is_empty()
            || decl.owner().is_some()
            || !decl.one_of_decls().is_empty()
            || !decl.index_decls().is_empty();
        if constrained {
            return Err(Error::unsupported(
                decl.name(),
                "a home or volatile entity declares no uniqueness, owner, one_of group or index",
            ));
        }
        whole_row(decl.name(), decl.field_decls())?;
        Ok(Self {
            name: decl.name(),
            scope: decl.scope(),
            fields: decl.field_decls(),
            key: None,
            table: decl.table(),
        })
    }

    /// The stored row of `slots`, one per declared field.
    pub(crate) fn encode(&self, slots: Vec<Option<Value>>) -> Result<Vec<Value>, Error> {
        if slots.len() != self.fields.len() {
            return Err(Error::unsupported(
                self.name,
                "a row has one slot per declared field",
            ));
        }
        Ok((self.fields.iter().zip(slots))
            .map(|(field, slot)| slot.unwrap_or_else(|| empty_slot(field.shape().kind())))
            .collect())
    }

    /// The declared slots of a stored row.
    pub(crate) fn decode(&self, row: &[Value]) -> Vec<Option<Value>> {
        (self.fields.iter().enumerate())
            .map(|(index, field)| {
                row.get(index)
                    .filter(|value| holds(field.shape().kind(), value))
                    .cloned()
            })
            .collect()
    }

    /// The key bytes of a keyed record, from its key field values in
    /// declaration order of the key.
    pub(crate) fn key_bytes(&self, key: &[Value]) -> Result<Vec<u8>, Error> {
        let fields = self.key.unwrap_or_default();
        let kinds = (fields.iter()).map(|at| {
            self.fields
                .get(usize::from(*at))
                .map(|field| field.shape().kind())
        });
        let typed = kinds
            .zip(key)
            .all(|(kind, value)| kind.is_some_and(|kind| holds(kind, value)));
        if key.len() != fields.len() || !typed {
            return Err(Error::unsupported(
                self.name,
                "a record is looked up by one value of each declared key field",
            ));
        }
        let mut bytes = Vec::new();
        for value in key {
            let column = encode_column(value)?;
            let length = u32::try_from(column.as_bytes().len())
                .map_err(|_| Error::unsupported(self.name, "a record key value is under 4 GiB"))?;
            bytes.extend(length.to_le_bytes());
            bytes.extend(column.as_bytes());
        }
        Ok(bytes)
    }

    /// The key field values of a keyed record's `slots`.
    pub(crate) fn key_of(&self, slots: &[Option<Value>]) -> Result<Vec<Value>, Error> {
        (self.key.unwrap_or_default().iter())
            .map(|at| {
                slots
                    .get(usize::from(*at))
                    .cloned()
                    .flatten()
                    .ok_or(Error::unsupported(
                        self.name,
                        "every key field of a record is present",
                    ))
            })
            .collect()
    }
}

/// Lowers every record over the entity `layouts`: each aspect
/// onto its entity's table, each `one_of` group as exclusive aspects, each
/// keyed record as a home-wide row.
pub(super) fn lower_records(
    (entities, declared): (&[EntityDecl], &[RecordDecl]),
    layouts: &BTreeMap<TableId, EntityLayout>,
    mut builder: SchemaBuilder,
) -> Result<(SchemaBuilder, Records), Error> {
    let mut records = Records::default();
    for record in declared {
        let (name, fields) = (record.name(), record.field_decls());
        let policies = whole_row(name, fields)?;
        match record.placement() {
            RecordPlacement::Aspect { of } => {
                let layout = layouts.get(&TableId::derive(of)).ok_or(Error::unsupported(
                    name,
                    "an aspect of a home or volatile entity is not lowered; key a record by the entity",
                ))?;
                let aspect = aspect_id(name, "record", 0);
                builder = builder.aspect(AspectDecl::fields(aspect, layout.table, &policies));
                let lowered = AspectLayout { aspect, fields };
                records.aspects.insert(name, lowered);
            }
            RecordPlacement::Keyed {
                scope: RowScope::Branch,
                ..
            } => {
                return Err(Error::unsupported(
                    name,
                    "a keyed branch record is an entity; declare it with WorthSchema",
                ));
            }
            RecordPlacement::Keyed { scope, key } => {
                let table = TableId::new(super::name_id("record", name));
                let home = HomeLayout {
                    name,
                    scope,
                    fields,
                    key: Some(key),
                    table,
                };
                records.homes.insert(name, home);
            }
        }
    }
    for entity in entities {
        for group in entity.one_of_decls() {
            let members = (group.aspects().iter())
                .map(|name| records.aspects.get(name).map(|a| a.aspect))
                .collect::<Option<Vec<_>>>()
                .ok_or(Error::Undeclared {
                    name: group.group(),
                })?;
            builder = builder.one_of(&members);
        }
    }
    Ok((builder, records))
}
