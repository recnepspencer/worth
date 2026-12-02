//! Typed refusals of a stock recurring rule's schedule action and
//! installation; its typed lifecycle and gate are declaration vocabulary.
use worth_query_execution::facade::application_contribution::WorthQueryOutputReadinessContractDenial;
use worth_query_execution::facade::primary_graph::WorthQueryConditionalRuntimeInstallationDenial;

pub use worth_query_declaration::facade::application_schema::{
    WorthQueryRecurringGate, WorthQueryRecurringGateBinding, WorthQueryRecurringLifecycle,
    WorthQueryRecurringLifecycleBinding,
};

/// Why a recurring rule's schedule action refused before any effect.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryRecurringRuleRefusal {
    /// The rule identifier names the hub row that scopes every rule.
    HubRuleIdentifier,
    /// The hub lifecycle is reserved for the hub row.
    HubLifecycle,
    /// The identifier cannot name the entity and its temporal occurrences.
    InvalidRuleKey,
    /// The rule has no successor revision.
    RevisionExhausted,
}

/// A recurring rule installation refusal: `stage` names the part that
/// refused and `cause` its typed denial.
#[doc(hidden)]
pub fn recurring_installation_denial(
    stage: &str,
    _cause: impl std::fmt::Debug,
) -> WorthQueryConditionalRuntimeInstallationDenial {
    WorthQueryOutputReadinessContractDenial::from_detail(format!("recurring rule {stage} refused"))
        .into()
}

worth_query_admission::query_denial_report!(
    WorthQueryRecurringRuleRefusal, "query.host.temporal.recurring_rule", "The recurring rule schedule was refused.",
    match {
        Self::HubRuleIdentifier | Self::HubLifecycle | Self::InvalidRuleKey | Self::RevisionExhausted => (InvalidInput),
    }
);
