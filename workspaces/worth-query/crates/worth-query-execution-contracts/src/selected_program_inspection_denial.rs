//! Pure selected-program inspection denial enum.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQuerySelectedProgramInspectionDenial {
    ReadExecution(
        Result<
            crate::provider_session_denial_kind::WorthQueryProviderSessionDenialKind,
            crate::provider_session_denial_kind::WorthQueryProviderSessionControlStopKind,
        >,
    ),
    ProgramSupportUnavailable,
    ProgramActivationUnavailable,
    ProgramActivationUnreadable,
    ProgramActivationUnrostered,
}

worth_query_admission::query_denial_report!(
    WorthQuerySelectedProgramInspectionDenial, "query.program.inspect", "The selected application program could not be inspected.",
    match {
        Self::ReadExecution(Ok(cause)) => (from cause),
        Self::ReadExecution(Err(cause)) => (from cause),
        Self::ProgramSupportUnavailable | Self::ProgramActivationUnavailable => (Unavailable),
        Self::ProgramActivationUnreadable | Self::ProgramActivationUnrostered => (Defect),
    }
);
