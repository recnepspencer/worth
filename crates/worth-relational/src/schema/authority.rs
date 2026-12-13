//! Principal identity in the installed schema.
use super::{Schema, SchemaBuilder};
use worth_id::{Domain, EntityId, SystemTable, TableId};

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
