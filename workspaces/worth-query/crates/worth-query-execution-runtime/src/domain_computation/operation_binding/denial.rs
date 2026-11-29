use worth_query_installation::facade::WorthQueryInstalledPackageIndexDenialKind;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryExecutionOperationBindingDenial {
    ForeignInstallationAuthority,
    InstalledOperation(WorthQueryInstalledPackageIndexDenialKind),
    ForeignGraphRuntime,
    InstalledGraphTopology,
    RequiredDomain(WorthQueryInstalledPackageIndexDenialKind),
    RequiredDomainTopology,
    InstalledSupportTopology,
}

worth_query_admission::query_denial_report!(WorthQueryExecutionOperationBindingDenial, denial => {
    use worth_query_admission::query_denial_description as description;
    match denial {
        Self::ForeignInstallationAuthority => description!(
            "query.runtime.execution_operation_binding.foreign_installation_authority",
            Conflict,
            "Execution operation binding: foreign installation authority.",
        ),
        Self::InstalledOperation(..) => description!(
            "query.runtime.execution_operation_binding.installed_operation",
            InvalidInput,
            "Execution operation binding: installed operation.",
        ),
        Self::ForeignGraphRuntime => description!(
            "query.runtime.execution_operation_binding.foreign_graph_runtime",
            Conflict,
            "Execution operation binding: foreign graph runtime.",
        ),
        Self::InstalledGraphTopology => description!(
            "query.runtime.execution_operation_binding.installed_graph_topology",
            InvalidInput,
            "Execution operation binding: installed graph topology.",
        ),
        Self::RequiredDomain(..) => description!(
            "query.runtime.execution_operation_binding.required_domain",
            InvalidInput,
            "Execution operation binding: required domain.",
        ),
        Self::RequiredDomainTopology => description!(
            "query.runtime.execution_operation_binding.required_domain_topology",
            InvalidInput,
            "Execution operation binding: required domain topology.",
        ),
        Self::InstalledSupportTopology => description!(
            "query.runtime.execution_operation_binding.installed_support_topology",
            InvalidInput,
            "Execution operation binding: installed support topology.",
        ),
    }
});

impl std::error::Error for WorthQueryExecutionOperationBindingDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        None
    }
}
