//! Entry failures keep the original typed cause and the exact envelope subject.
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
}
impl WorthQueryEditEnvelopeExecutionDenial {
    pub fn subject(&self) -> WorthQueryEditEnvelopeSubject {
        self.subject.clone()
    }
    pub fn cause(&self) -> &dyn Reportable {
        self.cause.as_ref()
    }
    pub(super) fn stage(
        ordinal: usize,
        binding: &'static str,
        cause: impl Reportable + Send,
    ) -> Self {
        Self {
            subject: WorthQueryEditEnvelopeSubject::Stage { ordinal, binding },
            cause: Box::new(cause),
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
        }
    }
}

worth_query_admission::query_denial_report!(WorthQueryEditEnvelopeExecutionDenial,
    denial => DenialDescription::forward(denial.cause());
    denial => Some(denial.cause() as &dyn std::error::Error)
);
