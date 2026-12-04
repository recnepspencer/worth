/// Why a workflow proposal could not bind to the branch's program: the installed spec
/// belongs to another schema, the adopted program could not be inspected, the branch runs
/// another program revision, or the branch advanced between selection and read-set
/// assembly.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorkflowProposalBindingDenial {
    ForeignSchema,
    SelectedProgramUnavailable,
    ProgramRevisionChanged,
    SelectedOccurrenceChanged,
}

impl std::fmt::Display for WorkflowProposalBindingDenial {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::ForeignSchema => "The workflow proposal belongs to another schema.",
            Self::SelectedProgramUnavailable => "The selected workflow program is unavailable.",
            Self::ProgramRevisionChanged => "The workflow program revision changed.",
            Self::SelectedOccurrenceChanged => "The selected workflow occurrence changed.",
        })
    }
}

impl std::error::Error for WorkflowProposalBindingDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        None
    }
}
