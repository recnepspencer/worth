//! Why a workflow vocabulary is refused at installation.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryApplicationWorkflowInstallationDenialKind {
    OperationNotInProgram,
    OperationNotInstalled,
    BirthBindingNotInstalled,
    SuccessionBindingNotInstalled,
    AssessmentNotInstalled,
    ApprovalNotInstalled,
    AuthoringCapabilityNotInstalled,
    InstanceStartCapabilityNotInstalled,
    AdvanceCapabilityNotInstalled,
    DuplicateVocabularyMember,
    MissingAuthoringCapability,
    MissingInstanceStartCapability,
    MissingAdvanceCapability,
    /// An instance is ended, migrated and continued under the instance-start
    /// capability at its subject. A birth whose created entity is not that
    /// capability's scope would start instances nothing could ever end.
    InstanceStartScopeExcludesBirthSubject,
    EmptyVocabulary,
    DefinitionLimitExceeded,
    UnsupportedDefinitionMember,
    /// Authored captured-target inputs have no native proposal producer installed yet.
    CapturedOperationInputsNotSupported,
    ForeignSchemaBinding,
    InvalidPolicy,
    ObservationNotImplemented,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryApplicationWorkflowInstallationDenial {
    kind: WorthQueryApplicationWorkflowInstallationDenialKind,
    subject: String,
}

impl WorthQueryApplicationWorkflowInstallationDenial {
    pub const fn kind(&self) -> WorthQueryApplicationWorkflowInstallationDenialKind {
        self.kind
    }

    pub fn subject(&self) -> &str {
        &self.subject
    }
}

impl std::fmt::Display for WorthQueryApplicationWorkflowInstallationDenial {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "application workflow installation denied: {:?} ({})",
            self.kind, self.subject
        )
    }
}

impl std::error::Error for WorthQueryApplicationWorkflowInstallationDenial {}

pub(in crate::application_program::workflow) fn denial(
    kind: WorthQueryApplicationWorkflowInstallationDenialKind,
    subject: impl Into<String>,
) -> WorthQueryApplicationWorkflowInstallationDenial {
    WorthQueryApplicationWorkflowInstallationDenial {
        kind,
        subject: subject.into(),
    }
}
