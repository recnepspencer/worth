use super::ApplicationCorrectionBinding;
use crate::application_schema::ApplicationSchema;

/// Observes the exact correction declared for an original mutation binding.
pub trait ApplicationCorrectionVisitor<Schema: ApplicationSchema>: Sized {
    type Output;

    fn unavailable(self) -> Self::Output;

    fn declared<Correction: ApplicationCorrectionBinding<Schema>>(self) -> Self::Output {
        self.unavailable()
    }
}
