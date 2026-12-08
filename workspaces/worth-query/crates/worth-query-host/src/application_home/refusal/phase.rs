//! Read-only opening diagnostics with the original owner held by the refusal.

use super::*;

/// Borrow of an opening refusal. Closing or retrying requires the owning refusal.
pub struct HomeOpenPhase<'refusal, Schema: ApplicationSchemaComposition, Program> {
    pub(super) failure: &'refusal OpenFailure<Schema, Program>,
}

impl<'refusal, Schema: ApplicationSchemaComposition, Program>
    HomeOpenPhase<'refusal, Schema, Program>
{
    pub fn detail(&self) -> String {
        self.failure.detail()
    }

    pub fn preparation_denial(&self) -> Option<&'refusal WorthQueryApplicationPreparationDenial> {
        match self.failure {
            OpenFailure::Preparation(cause) => Some(cause),
            _ => None,
        }
    }

    pub fn secret_custody_denial(&self) -> Option<super::super::SecretHomeOpenDenial> {
        match self.failure {
            OpenFailure::SecretCustody(cause) => Some(*cause),
            _ => None,
        }
    }

    pub fn binding_denial(
        &self,
    ) -> Option<&'refusal worth_query_installation::facade::WorthQueryHomeBindingDenial> {
        match self.failure {
            OpenFailure::Binding { cause, .. } => Some(cause),
            _ => None,
        }
    }

    pub fn physical_denial(&self) -> Option<&'refusal ApplicationHomeOpenRefusal> {
        match self.failure {
            OpenFailure::Physical { cause, .. } => Some(cause),
            _ => None,
        }
    }

    pub fn native_preparation_denial(
        &self,
    ) -> Option<&'refusal ApplicationHomeNativeSchemaPreparationDenial> {
        match self.failure {
            OpenFailure::NativePreparation { cause, .. } => Some(cause),
            _ => None,
        }
    }

    /// The Query denial for a Native checkpoint recovery stop.
    pub fn checkpoint_recovery_denial(&self) -> Option<WorthQueryPrimaryGraphInstallationDenial> {
        let cause = match self.failure {
            OpenFailure::Physical { cause, .. } => cause,
            OpenFailure::NativeReadmission { home, .. } => home.reason(),
            _ => return None,
        };
        let cause = cause.native_recovery_cause()?;
        Some(map_checkpoint_recovery_stop(cause.clone()))
    }

    pub fn existing_native_finalization_denial(
        &self,
    ) -> Option<&'refusal WorthQueryPrimaryGraphInstallationDenial> {
        match self.failure {
            OpenFailure::ExistingNativeFinalization { query, .. } => Some(query.reason()),
            _ => None,
        }
    }

    pub fn existing_query_attachment_detail(&self) -> Option<String> {
        match self.failure {
            OpenFailure::ExistingQueryAttachment { query, .. } => Some(query.detail()),
            _ => None,
        }
    }

    /// The typed denial behind `existing_query_attachment_detail`'s summary.
    pub fn existing_query_attachment_denial(
        &self,
    ) -> Option<&'refusal WorthQueryPrimaryGraphInstallationDenial> {
        match self.failure {
            OpenFailure::ExistingQueryAttachment { query, .. } => query.installation_denial(),
            _ => None,
        }
    }

    pub fn initialization_denial(&self) -> Option<&'refusal QueryHomeInitialStateDenial> {
        match self.failure {
            OpenFailure::InitialState { cause, .. } => Some(cause),
            _ => None,
        }
    }

    pub fn existing_root_denial(&self) -> Option<&'refusal ApplicationHomeQueryRootDenial> {
        match self.failure {
            OpenFailure::ExistingWorldRoot { cause, .. } => Some(cause),
            _ => None,
        }
    }

    /// The actual refusal encountered while retiring abandoned modal forks.
    pub fn gesture_recovery_denial(&self) -> Option<&'refusal super::super::GestureRecoveryDenial> {
        match self.failure {
            OpenFailure::GestureRecovery { cause, .. } => Some(cause.as_ref()),
            _ => None,
        }
    }

    pub fn custody_readmission_denial(&self) -> Option<&'refusal HomeCustodyReadmissionDenial> {
        match self.failure {
            OpenFailure::CustodyReadmission { cause, .. } => Some(cause),
            _ => None,
        }
    }
}

impl<Schema: ApplicationSchemaComposition, Program> std::fmt::Debug
    for HomeOpenPhase<'_, Schema, Program>
{
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_tuple("HomeOpenPhase")
            .field(&self.detail())
            .finish()
    }
}
