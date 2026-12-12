//! What a schema tells the spine about authority beyond its policy: the
//! table the program's principals are minted in, and the rule that a path
//! rule compares only fields every reader may see.

use worth_authz::{FieldPolicy, Hop};
use worth_id::{Domain, EntityId, SchemaAspectId, SystemTable, TableId};

use super::{AspectDecl, Catalog, Schema, SchemaBuilder};
use crate::Error;

impl Schema {
    /// The principal the key names, in the program's principal table when declared.
    pub fn principal_named(&self, key: &[u8]) -> EntityId {
        EntityId::new(self.registration_table(), Domain::Principal.slot(key), 0)
    }

    pub(crate) fn registration_table(&self) -> TableId {
        self.principal_table()
            .unwrap_or(SystemTable::HostPrincipals.table())
    }

    /// The table the program's principals are minted in, when it declares
    /// one: a row of it is a principal's placement, never a group.
    pub(crate) fn principal_table(&self) -> Option<TableId> {
        self.0.principal
    }
}

impl SchemaBuilder {
    /// Declares `table` the one table the program's principals are minted
    /// in.
    pub fn principals(mut self, table: TableId) -> Self {
        self.0.principal = Some(table);
        self
    }
}

/// Refuses a principal table the schema does not declare, and a path rule
/// whose hop predicate compares a field not open to every reader: its
/// outcome is visible to every reader it decides.
pub(super) fn validate<'c>(
    catalog: &'c Catalog,
    aspect: &impl Fn(&SchemaAspectId) -> Result<&'c AspectDecl, Error>,
) -> Result<(), Error> {
    if let Some(table) = catalog.principal
        && !catalog.tables.contains(&table)
    {
        return Err(Error::UnknownTable(table));
    }
    let hops = catalog
        .policy
        .path_rules()
        .iter()
        .flat_map(|rule| rule.hops());
    for predicate in hops.filter_map(Hop::predicate) {
        let field = predicate.field();
        if aspect(&field.aspect())?.field_policy(field.index()) != Some(FieldPolicy::Open) {
            return Err(Error::Schema(
                "a path rule compares a field that is not open to every reader",
            ));
        }
    }
    Ok(())
}
