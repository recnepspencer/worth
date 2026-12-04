//! Scope deletion is portable meaning and must be readmitted with exact access.
use super::{ApplicationOperationBodyProgram, ArchiveDecodeAuthority};
use crate::application_schema::ApplicationOperationProgramTarget;

impl ApplicationOperationBodyProgram {
    /// Whether the body deletes its admitted scope entity.
    pub fn deletes_scope(&self) -> bool {
        self.deletes_scope
    }

    /// Carriage for archive decoding. Fresh declaration admission checks scope and access.
    pub fn with_untrusted_scope_deletion(
        mut self,
        _: ArchiveDecodeAuthority,
        deletes_scope: bool,
    ) -> Self {
        self.deletes_scope = deletes_scope;
        self
    }

    pub(in crate::application_schema::operation_definition::body) fn has_valid_scope_deletion(
        &self,
    ) -> bool {
        !self.deletes_scope
            || (self.scope_entity().is_some()
                && self
                    .scope_fields()
                    .iter()
                    .all(|step| step.write_target().is_none())
                && self.creation().is_none()
                && self.reference_inputs().is_empty()
                && self.path_value_assignments().is_empty()
                && self.retirements().is_empty()
                && self.outputs().is_empty()
                && self.succession().is_none())
    }

    pub(in crate::application_schema::operation_definition) fn scope_delete_target(
        &self,
    ) -> Option<ApplicationOperationProgramTarget> {
        if self.deletes_scope {
            self.scope_entity()
                .map(|scope| ApplicationOperationProgramTarget::Delete {
                    entity: scope.to_owned(),
                })
        } else {
            None
        }
    }
}
