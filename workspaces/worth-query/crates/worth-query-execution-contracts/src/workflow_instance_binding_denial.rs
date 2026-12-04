/// Why a workflow instance request could not bind to the branch's program: the installed
/// spec belongs to another schema, the adopted program could not be inspected, the branch
/// runs another program revision, or the branch advanced between selection and read-set
/// assembly.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorkflowInstanceBindingDenial {
    ForeignSchema,
    SelectedProgramUnavailable,
    ProgramRevisionChanged,
    SelectedOccurrenceChanged,
}

impl std::fmt::Display for WorkflowInstanceBindingDenial {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::ForeignSchema => "The workflow instance belongs to another schema.",
            Self::SelectedProgramUnavailable => "The selected workflow program is unavailable.",
            Self::ProgramRevisionChanged => "The workflow program revision changed.",
            Self::SelectedOccurrenceChanged => "The selected workflow occurrence changed.",
        })
    }
}

impl std::error::Error for WorkflowInstanceBindingDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        None
    }
}
