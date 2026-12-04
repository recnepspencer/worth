//! The scope entity is the only deletion target an authored body can select.
use crate::application_schema::{ApplicationEntityRef, OperationDeletes, OperationReads};

use super::{ApplicationOperationBodyAuthoringDenial as Denial, ApplicationOperationBodyBuilder};

impl<Schema, Operation, Input> ApplicationOperationBodyBuilder<Schema, Operation, Input> {
    /// Deletes the admitted scope using the operation's declared deletion access.
    /// The body may guard the deletion with reads and requirements.
    pub fn delete<Entity>(
        mut self,
        entity: ApplicationEntityRef<Schema, Entity>,
    ) -> Result<Self, Denial>
    where
        Entity: OperationReads<Operation> + OperationDeletes<Operation>,
    {
        if self.deletes_scope {
            return Err(Denial::InvalidScopeDeletion);
        }
        self.in_named_scope(entity.name())?;
        self.deletes_scope = true;
        Ok(self)
    }
}
