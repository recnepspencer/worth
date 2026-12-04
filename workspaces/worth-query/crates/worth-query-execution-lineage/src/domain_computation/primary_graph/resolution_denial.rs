use worth_query_execution_contracts::facade::WorthQueryPrincipalResolutionDenial;
use worth_query_execution_contracts::facade::WorthQueryPrincipalResolutionDenialKind;
use worth_query_execution_contracts::facade::WorthQueryPrincipalResolutionRefusalKind as PrincipalRefusal;
use worth_query_installation::facade::WorthQueryPrincipalBindingInstallationDenialKind;
use worth_relational::facade::indexes::BoundedEntityFieldLookupDenialKind;

pub fn principal_binding_resolution_denial(
    kind: WorthQueryPrincipalBindingInstallationDenialKind,
    binding: &str,
) -> WorthQueryPrincipalResolutionDenial {
    let resolution_kind = match kind {
        WorthQueryPrincipalBindingInstallationDenialKind::ForeignRuntime => {
            WorthQueryPrincipalResolutionDenialKind::Refused(PrincipalRefusal::ForeignRuntime)
        }
        WorthQueryPrincipalBindingInstallationDenialKind::StaleGeneration => {
            WorthQueryPrincipalResolutionDenialKind::Refused(PrincipalRefusal::StaleInstalledSchema)
        }
        WorthQueryPrincipalBindingInstallationDenialKind::BindingNotInstalled
        | WorthQueryPrincipalBindingInstallationDenialKind::BindingMeaningChanged
        | WorthQueryPrincipalBindingInstallationDenialKind::PackageIdentityChanged
        | WorthQueryPrincipalBindingInstallationDenialKind::SchemaMeaningChanged
        | WorthQueryPrincipalBindingInstallationDenialKind::AuthorityMismatch => {
            WorthQueryPrincipalResolutionDenialKind::Refused(PrincipalRefusal::BindingNotInstalled)
        }
    };
    resolution_denial(resolution_kind, binding)
}

pub fn entity_lookup_resolution_denial(
    kind: BoundedEntityFieldLookupDenialKind,
    binding: &str,
) -> WorthQueryPrincipalResolutionDenial {
    let resolution_kind = match kind {
        BoundedEntityFieldLookupDenialKind::Execution(cause) => {
            return relational_read_denial(cause, binding)
        }
        BoundedEntityFieldLookupDenialKind::SnapshotUnavailable => {
            WorthQueryPrincipalResolutionDenialKind::Refused(PrincipalRefusal::StalePrincipalProof)
        }
        BoundedEntityFieldLookupDenialKind::IndexNotInstalled
        | BoundedEntityFieldLookupDenialKind::WrongIndexKind
        | BoundedEntityFieldLookupDenialKind::ExactGenerationUnavailable
        | BoundedEntityFieldLookupDenialKind::InvalidCandidateLimit => {
            WorthQueryPrincipalResolutionDenialKind::Refused(
                PrincipalRefusal::IdentityIndexUnavailable,
            )
        }
        BoundedEntityFieldLookupDenialKind::CorruptIndexEntries
        | BoundedEntityFieldLookupDenialKind::StorageParityMismatch => {
            WorthQueryPrincipalResolutionDenialKind::Refused(PrincipalRefusal::CorruptIdentityIndex)
        }
    };
    resolution_denial(resolution_kind, binding)
}

pub fn principal_index_currency_denial(
    denial: worth_query_execution_contracts::facade::WorthQueryPrimaryIndexCurrencyDenial,
    binding: &str,
) -> WorthQueryPrincipalResolutionDenial {
    let kind = match denial {
        worth_query_execution_contracts::facade::WorthQueryPrimaryIndexCurrencyDenial::Execution(stop) => {
            let stop = crate::facade::primary_graph::relational_execution_kind(stop, None);
            let kind = match stop {
                Ok(kind) => WorthQueryPrincipalResolutionDenialKind::Stopped(Ok(kind)),
                Err(
                    crate::domain_computation::WorthQueryProviderSessionControlStopKind::Cancelled,
                ) => WorthQueryPrincipalResolutionDenialKind::Stopped(Err(
                    crate::domain_computation::WorthQueryProviderSessionControlStopKind::Cancelled,
                )),
                Err(
                    crate::domain_computation::WorthQueryProviderSessionControlStopKind::TimedOut,
                ) => WorthQueryPrincipalResolutionDenialKind::Stopped(Err(
                    crate::domain_computation::WorthQueryProviderSessionControlStopKind::TimedOut,
                )),
            };
            return resolution_denial(kind, binding);
        }

        worth_query_execution_contracts::facade::WorthQueryPrimaryIndexCurrencyDenial::Basis(
            super::WorthQueryExactBasisSnapshotDenial::BranchMaterializationSuspended,
        ) => WorthQueryPrincipalResolutionDenialKind::Refused(
            PrincipalRefusal::BranchMaterializationSuspended,
        ),
        worth_query_execution_contracts::facade::WorthQueryPrimaryIndexCurrencyDenial::IndexUnavailable(_)
        | worth_query_execution_contracts::facade::WorthQueryPrimaryIndexCurrencyDenial::Basis(
            super::WorthQueryExactBasisSnapshotDenial::BranchObservationUnavailable
            | super::WorthQueryExactBasisSnapshotDenial::RetentionCapacityExhausted
            | super::WorthQueryExactBasisSnapshotDenial::RetentionIdentityExhausted
            | super::WorthQueryExactBasisSnapshotDenial::ForeignRuntime { .. }
            | super::WorthQueryExactBasisSnapshotDenial::ActiveSnapshotCapacityExhausted { .. }
            | super::WorthQueryExactBasisSnapshotDenial::SnapshotIdentityExhausted,
        ) => WorthQueryPrincipalResolutionDenialKind::Refused(
            PrincipalRefusal::IdentityIndexUnavailable,
        ),
        worth_query_execution_contracts::facade::WorthQueryPrimaryIndexCurrencyDenial::Basis(
            super::WorthQueryExactBasisSnapshotDenial::BranchIdentityUnavailable,
        ) => WorthQueryPrincipalResolutionDenialKind::Refused(
            PrincipalRefusal::IdentityIndexUnavailable,
        ),
    };
    resolution_denial(kind, binding)
}

pub fn resolution_denial(
    kind: WorthQueryPrincipalResolutionDenialKind,
    binding: impl Into<String>,
) -> WorthQueryPrincipalResolutionDenial {
    WorthQueryPrincipalResolutionDenial::new(kind, binding)
}

pub fn query_read_resolution_denial(
    stop: worth_relational::facade::runtime::QueryReadExecutionStop,
    binding: &str,
) -> WorthQueryPrincipalResolutionDenial {
    use crate::domain_computation::WorthQueryProviderSessionControlStopKind as Control;
    use worth_query_execution_contracts::facade::WorthQueryPrincipalResolutionDenialKind as Kind;
    let kind = match worth_query_execution_contracts::facade::query_read_execution_kind(&stop) {
        Ok(Some(kind)) => Kind::Stopped(Ok(kind)),
        Ok(None) => Kind::Refused(PrincipalRefusal::StalePrincipalProof),
        Err(Control::Cancelled) => Kind::Stopped(Err(
            crate::domain_computation::WorthQueryProviderSessionControlStopKind::Cancelled,
        )),
        Err(Control::TimedOut) => Kind::Stopped(Err(
            crate::domain_computation::WorthQueryProviderSessionControlStopKind::TimedOut,
        )),
    };
    WorthQueryPrincipalResolutionDenial::new(kind, binding).with_native_query_read_stop(stop)
}

pub fn relational_read_denial(
    cause: worth_relational::facade::transactions::RelationalExecutionDenialCause,
    binding: &str,
) -> WorthQueryPrincipalResolutionDenial {
    use crate::domain_computation::WorthQueryProviderSessionControlStopKind as Control;
    let kind = match super::provider::relational_execution_denial::relational_execution_kind(
        cause, None,
    ) {
        Ok(kind) => WorthQueryPrincipalResolutionDenialKind::Stopped(Ok(kind)),
        Err(Control::Cancelled) => WorthQueryPrincipalResolutionDenialKind::Stopped(Err(
            crate::domain_computation::WorthQueryProviderSessionControlStopKind::Cancelled,
        )),
        Err(Control::TimedOut) => WorthQueryPrincipalResolutionDenialKind::Stopped(Err(
            crate::domain_computation::WorthQueryProviderSessionControlStopKind::TimedOut,
        )),
    };
    resolution_denial(kind, binding)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suspended_materialization_is_not_reported_as_an_index_outage() {
        let denial = principal_index_currency_denial(
            worth_query_execution_contracts::facade::WorthQueryPrimaryIndexCurrencyDenial::Basis(
                super::super::WorthQueryExactBasisSnapshotDenial::BranchMaterializationSuspended,
            ),
            "principal",
        );

        assert_eq!(
            denial.kind(),
            WorthQueryPrincipalResolutionDenialKind::Refused(
                PrincipalRefusal::BranchMaterializationSuspended
            )
        );
    }
}
