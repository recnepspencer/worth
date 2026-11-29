//! Entry failures keep the original typed cause and the exact envelope subject.
use super::WorthQueryApplicationUncommitted;
use worth_query_admission::integration::denial_report::{report::Reportable, DenialDescription};
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorthQueryEditEnvelopeSubject {
    Envelope {
        program: String,
    },
    Stage {
        ordinal: usize,
        binding: &'static str,
    },
}
#[derive(Debug)]
pub struct WorthQueryEditEnvelopeExecutionDenial {
    subject: WorthQueryEditEnvelopeSubject,
    cause: Box<dyn Reportable + Send>,
    uncommitted: Option<Box<WorthQueryApplicationUncommitted>>,
}
impl WorthQueryEditEnvelopeExecutionDenial {
    pub fn subject(&self) -> WorthQueryEditEnvelopeSubject {
        self.subject.clone()
    }
    pub fn cause(&self) -> &dyn Reportable {
        self.cause.as_ref()
    }
    /// The abort outcome when candidate assembly had already begun.
    pub fn uncommitted(&self) -> Option<&WorthQueryApplicationUncommitted> {
        self.uncommitted.as_deref()
    }

    pub fn into_uncommitted(self) -> Option<WorthQueryApplicationUncommitted> {
        self.uncommitted.map(|outcome| *outcome)
    }

    pub(super) fn with_uncommitted(mut self, outcome: WorthQueryApplicationUncommitted) -> Self {
        self.uncommitted = Some(Box::new(outcome));
        self
    }

    pub fn from_advancement(
        program: &str,
        cause: worth_query_execution::facade::application_contribution::WorthQueryAdvancementDenial,
    ) -> Self {
        Self::envelope(program, cause)
    }

    pub(super) fn stage(
        ordinal: usize,
        binding: &'static str,
        cause: impl Reportable + Send,
    ) -> Self {
        Self {
            subject: WorthQueryEditEnvelopeSubject::Stage { ordinal, binding },
            cause: Box::new(cause),
            uncommitted: None,
        }
    }
    pub(in crate::application_entry) fn envelope(
        program: &str,
        cause: impl Reportable + Send,
    ) -> Self {
        Self {
            subject: WorthQueryEditEnvelopeSubject::Envelope {
                program: program.to_owned(),
            },
            cause: Box::new(cause),
            uncommitted: None,
        }
    }
}

worth_query_admission::query_denial_report!(WorthQueryEditEnvelopeExecutionDenial,
    denial => DenialDescription::forward(denial.cause());
    denial => Some(denial.cause() as &dyn std::error::Error)
);
