//! A related ability scope belongs to a read-only operation with one terminal entity kind.
use super::*;
use crate::application_query::WorthQueryInstalledRootPath;
use worth_query_declaration::facade::application_query::{
    ApplicationQueryRootPathSourceKind as Source, ApplicationQueryRootPathTraversal as Traversal,
};

impl WorthQueryApplicationOperationCompilation<'_> {
    pub(super) fn compile_reading_scope_path(
        &self,
        abilities: &[WorthQueryInstalledAbilityRequirement],
    ) -> Result<Option<WorthQueryInstalledRootPath>, WorthQueryApplicationOperationInstallationDenial>
    {
        let mut paths = self.members.iter().filter_map(|member| match member {
            ApplicationSchemaMember::OperationReadingScopePath { operation, path }
                if operation == &self.operation =>
            {
                Some(path)
            }
            _ => None,
        });
        let Some(path) = paths.next() else {
            return Ok(None);
        };
        let has_mutation = self.members.iter().any(|member| {
            matches!(member,
                ApplicationSchemaMember::ApplicationMutation { description }
                    if description.operation() == self.operation
            )
        });
        if paths.next().is_some()
            || abilities.is_empty()
            || abilities
                .iter()
                .any(|ability| ability.scope_entity() != path.terminal_entity())
            || has_mutation
            || self.portable_contract.body().is_some()
            || !self.portable_contract.touches().is_empty()
            || !self.portable_contract.emissions().is_empty()
            || self.external_effect.is_declared()
            || self.portable_aftermath.is_some()
            || path.steps().is_empty()
            || !path.guards().is_empty()
            || path.steps().iter().any(|step| {
                step.source_kind() != Source::Stored || step.traversal() != Traversal::OneHop
            })
        {
            return Err(operation_denial(
                WorthQueryApplicationOperationInstallationDenialKind::InvalidGraphObligationContract,
                &self.operation,
            ));
        }
        Ok(Some(WorthQueryInstalledRootPath::from_meaning(path)))
    }
}
