//! The indexed join from a global identity to a branch grant subject.
use super::fork_ceiling::IdentityBasis;
use super::{
    entity_lookup_resolution_denial, principal_admission_denial, resolution_denial, AspectValue,
    BoundedIndexParityMode, EntityId, PrincipalRefusal, WorthQueryPrincipalResolutionDenial,
    WorthQueryPrincipalResolutionDenialKind, WorthQueryPrincipalResolutionMode,
};
use crate::domain_computation::primary_graph::index_currency::{
    ensure_selected_field_indexes_admitted, SelectedFieldIndexAdmissionStop,
};
use worth_query_execution_layout::facade::schema_layout::{
    GlobalPrincipalSubjectLayout, WorthQueryPrimaryGraphLayout,
};
use worth_relational::facade::indexes::{
    BoundedEntityFieldLookupDenialKind, BoundedEntityFieldSelectedLookup,
};

impl IdentityBasis<'_> {
    pub(super) fn global_grant_subject(
        &self,
        layout: &WorthQueryPrimaryGraphLayout,
        subject: &GlobalPrincipalSubjectLayout,
        key: &AspectValue,
        binding: &str,
        mode: WorthQueryPrincipalResolutionMode,
    ) -> Result<EntityId, WorthQueryPrincipalResolutionDenial> {
        let denied = |reason| {
            resolution_denial(
                WorthQueryPrincipalResolutionDenialKind::Refused(reason),
                binding,
            )
        };
        let field = layout
            .equality_field(&subject.entity, &subject.aspect, &subject.field)
            .filter(|field| field.unique)
            .ok_or_else(|| denied(PrincipalRefusal::BindingNotInstalled))?;
        let index = field
            .equality_index_id
            .ok_or_else(|| denied(PrincipalRefusal::IdentityIndexUnavailable))?;
        let view = self
            .relational
            .read_truth()
            .project_snapshot_in_request(self.snapshot, self.execution)
            .map_err(|cause| {
                entity_lookup_resolution_denial(
                    BoundedEntityFieldLookupDenialKind::Execution(cause),
                    binding,
                )
            })?
            .ok_or_else(|| denied(PrincipalRefusal::StalePrincipalProof))?;
        let parity = match mode {
            WorthQueryPrincipalResolutionMode::Ordinary => BoundedIndexParityMode::Production,
            WorthQueryPrincipalResolutionMode::Certification => {
                BoundedIndexParityMode::Certification
            }
        };
        let lookup = || {
            self.relational
                .index_access()
                .execute_bounded_entity_field_lookup(
                    BoundedEntityFieldSelectedLookup::new(
                        &view,
                        index,
                        subject.kind,
                        &field.locator,
                        key,
                        2,
                    ),
                    parity,
                    self.execution,
                )
        };
        let found = match lookup() {
            Err(cause)
                if matches!(
                    cause.kind(),
                    BoundedEntityFieldLookupDenialKind::ExactGenerationUnavailable
                ) =>
            {
                ensure_selected_field_indexes_admitted(
                    self.execution,
                    self.relational,
                    self.basis,
                    &[index],
                )
                .map_err(|stop| match stop {
                    SelectedFieldIndexAdmissionStop::Admission(stop) => {
                        principal_admission_denial(stop, binding)
                    }
                    SelectedFieldIndexAdmissionStop::Native => {
                        denied(PrincipalRefusal::IdentityIndexUnavailable)
                    }
                })?;
                lookup()
            }
            result => result,
        }
        .map_err(|cause| entity_lookup_resolution_denial(cause.kind(), binding))?;
        match found.candidate_entity_ids() {
            [entity] if !found.overflowed() => Ok(*entity),
            [] if !found.overflowed() => Err(denied(PrincipalRefusal::MissingPrincipalTarget)),
            _ => Err(denied(PrincipalRefusal::AmbiguousPrincipalTarget)),
        }
    }
}
