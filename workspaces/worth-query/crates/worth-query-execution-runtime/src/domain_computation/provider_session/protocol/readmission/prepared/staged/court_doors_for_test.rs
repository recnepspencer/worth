//! Sealed test doors over this module's private members.
use super::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WorthQueryApplicationAttemptBindingMismatch;

impl<'run> WorthQuerySessionBoundReadsAndEffects<'run> {}

impl WorthQuerySessionReadAuthority<'_> {
    #[doc(hidden)]
    pub fn session_for_test(&self) -> WorthQueryProviderSessionView<'_> {
        Self::session(self)
    }
}

impl<'run> WorthQuerySessionBoundReadsAndEffects<'run> {
    #[doc(hidden)]
    pub fn bind_application_attempt_for_test<B: crate::ports::SessionBoundAttemptBasisPort>(
        &self,
        basis: B,
    ) -> Result<B::Affinity, WorthQueryApplicationAttemptBindingMismatch> {
        basis
            .bind_to_session_bound_reads(self)
            .map_err(|()| WorthQueryApplicationAttemptBindingMismatch)
    }
}

impl<'run> WorthQuerySessionBoundReadsAndEffects<'run> {
    #[doc(hidden)]
    pub fn provider_session_terminal_binding_for_test(
        &self,
    ) -> super::super::super::super::WorthQueryProviderSessionTerminalBinding {
        Self::provider_session_terminal_binding(self)
    }
}
