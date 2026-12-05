//! The root a coupled producer wave assembles under: an authored application
//! attempt, or a settlement commit. A settlement is not an operation, so it has
//! no attempt, idempotency, outcome or emissions; it owns only its wave's
//! retained discovery reads.
use crate::domain_computation::primary_graph::application_attempt::provider_binding::registration::provider_registration::candidate_read_support::CandidateReadSupports;
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenialKind as Kind;
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenial as Denial;
use crate::domain_computation::provider_session::WorthQueryProviderSessionTerminalBinding;

/// Who owns a coupled wave's candidate-read support.
pub enum WorthQueryCoupledRoot {
    /// An authored attempt registered with the provider; its record holds the
    /// support, found again by its terminal session.
    Application(WorthQueryProviderSessionTerminalBinding),
    /// A settlement commit; this root holds the support itself.
    Settlement(WorthQuerySettlementCoupledRoot),
}

/// A settlement's own coupled root. It authors no stage, so it retains only
/// what its producers' discovery read on the candidate.
#[derive(Default)]
pub struct WorthQuerySettlementCoupledRoot {
    support: std::sync::Mutex<CandidateReadSupports>,
}

impl WorthQuerySettlementCoupledRoot {
    /// The reads this settlement's wave retained. Exclusive access: once its
    /// assembly ends nothing else borrows the root, so no gate is taken.
    pub fn candidate_read_support(&mut self) -> &[super::RetainedCandidateRead] {
        self.support
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .retained()
    }

    /// Transfer the wave's retained reads and their funding into publication.
    pub(super) fn take_candidate_read_support(&self) -> CandidateReadSupports {
        let mut guard = self
            .support
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        std::mem::take(&mut *guard)
    }
}

impl WorthQueryCoupledRoot {
    /// A fresh settlement root, holding no retained read.
    pub fn settlement() -> Self {
        Self::Settlement(WorthQuerySettlementCoupledRoot::default())
    }

    /// The registered attempt's terminal session; a settlement has none.
    pub fn application(&self) -> Option<&WorthQueryProviderSessionTerminalBinding> {
        match self {
            Self::Application(session) => Some(session),
            Self::Settlement(_) => None,
        }
    }

    /// The settlement root when this wave is rooted in a settlement commit.
    pub fn settlement_root(&self) -> Option<&WorthQuerySettlementCoupledRoot> {
        match self {
            Self::Settlement(root) => Some(root),
            Self::Application(_) => None,
        }
    }

    /// The application root, or the refusal a settlement root earns where only
    /// an authored attempt may act (`subject` names the act).
    pub(in crate::domain_computation::primary_graph) fn require_application(
        &self,
        subject: &'static str,
    ) -> Result<&WorthQueryProviderSessionTerminalBinding, Denial> {
        self.application()
            .ok_or_else(|| Denial::new(Kind::ForeignPhase, subject))
    }
}

impl super::WorthQueryPrimaryGraphProvider {
    /// Run `act` on the support store `root` owns: the registered attempt's,
    /// under the attempt gate, or the settlement root's own.
    pub(in crate::domain_computation::primary_graph) fn with_root_support<R>(
        &self,
        root: &WorthQueryCoupledRoot,
        act: impl FnOnce(&mut CandidateReadSupports) -> Result<R, Denial>,
    ) -> Result<R, Denial> {
        match root {
            WorthQueryCoupledRoot::Application(session) => {
                let mut attempts = self.attempts.lock().unwrap_or_else(|p| p.into_inner());
                act(attempts
                    .query_support_root(session)?
                    .candidate_read_supports_mut())
            }
            WorthQueryCoupledRoot::Settlement(root) => {
                act(&mut root.support.lock().unwrap_or_else(|p| p.into_inner()))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every Application-only door (the authored prefix's retention among
    /// them) asks the root first; a settlement earns `ForeignPhase` there.
    #[test]
    fn a_settlement_root_is_foreign_where_only_an_attempt_may_act() {
        let root = WorthQueryCoupledRoot::settlement();
        assert!(root.application().is_none());
        let refused = root
            .require_application("a settlement root authors no stage")
            .err()
            .expect("a settlement has no attempt to act for");
        assert_eq!(refused.kind(), Kind::ForeignPhase);
    }
}
