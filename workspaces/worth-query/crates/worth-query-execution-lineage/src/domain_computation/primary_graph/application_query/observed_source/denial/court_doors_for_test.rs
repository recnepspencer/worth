//! Sealed test doors over this module's private members.
use super::*;

impl WorthQuerySourceExpectationDenial {
    #[doc(hidden)]
    pub fn source_retention_denied_for_test(
        subject: &str,
        denial: worth_query_execution_contracts::facade::StoreDenial,
    ) -> Self {
        Self::source_retention_denied(subject, denial)
    }
}

impl WorthQuerySourceExpectationDenial {
    #[doc(hidden)]
    pub fn admission_authorization_for_test(
        subject: &str,
        denial: worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenial,
    ) -> Self {
        Self::admission_authorization(subject, denial)
    }
}
