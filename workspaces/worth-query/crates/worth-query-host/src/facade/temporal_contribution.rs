//! Desktop temporal registration and bounded caller-pumped catch-up.
//!
//! A recurring rule is declared with [`WorthQueryRecurringRule`] on a unit
//! marker and pumped with `session.schedule().catch_up_until::<Rule>(..)`.

pub use crate::temporal_contribution::{
    install_desktop_temporal_clock_operation, install_desktop_temporal_operation,
    pump_temporal_catch_up, pump_temporal_catch_up_observing, pump_temporal_catch_up_until,
    pump_temporal_catch_up_until_observing, WorthQueryAlwaysReadyTemporalPredicate,
    WorthQueryDesktopClockAdvanceDenial, WorthQueryDesktopClockHandle,
    WorthQueryDesktopClockSource, WorthQueryDesktopTemporalBindingSpec,
    WorthQueryDesktopTemporalHomeBinding, WorthQueryDesktopTemporalInstallationDenial,
    WorthQueryDesktopTemporalNodeSpec, WorthQueryInstalledDesktopTemporal,
    WorthQueryInstalledDesktopTemporalClock, WorthQueryTemporalCatchUpClockStop,
    WorthQueryTemporalCatchUpDenial, WorthQueryTemporalCatchUpPolicy,
    WorthQueryTemporalCatchUpReport, WorthQueryTemporalCatchUpStatus,
    WorthQueryTemporalOccurrenceRefusal, WorthQueryTemporalOccurrenceRefusalKind,
    DEFAULT_DESKTOP_TEMPORAL_MAX_MEMORY_BYTES, DEFAULT_DESKTOP_TEMPORAL_MAX_WORK,
    MAX_TEMPORAL_CATCH_UP_STEPS,
};
#[doc(hidden)]
pub use crate::temporal_contribution::{
    recurring_fire_invocation_failure, recurring_installation_denial, recurring_invocation_failure,
    recurring_next_occurrence_with_schedule,
};
pub use crate::temporal_contribution::{
    WorthQueryRecurringClock, WorthQueryRecurringConfig, WorthQueryRecurringFire,
    WorthQueryRecurringFireDenial, WorthQueryRecurringFireHook, WorthQueryRecurringGate,
    WorthQueryRecurringGateBinding, WorthQueryRecurringInvoker, WorthQueryRecurringLifecycle,
    WorthQueryRecurringLifecycleBinding, WorthQueryRecurringNode, WorthQueryRecurringNodeDenial,
    WorthQueryRecurringOccurrence, WorthQueryRecurringOccurrenceBinding, WorthQueryRecurringOwner,
    WorthQueryRecurringProjector, WorthQueryRecurringRow, WorthQueryRecurringRuleIdentity,
    WorthQueryRecurringRuleRefusal, WorthQueryRecurringScheduleDecision,
    WorthQueryRecurringTargetedFireHook,
};

pub use worth_query_execution::facade::primary_graph::{
    WorthQueryTemporalInvocationFailure, WorthQueryTemporalInvocationFailureKind,
};
pub use worth_query_macros::WorthQueryRecurringRule;

pub use worth_query_declaration::facade::conditional::*;
pub use worth_query_installation::facade::{
    WorthQueryConditionalEvaluationCondition, WorthQueryDeltaThreshold,
};

pub use worth_runtime_bridge::facade::BridgeManagedTemporalDenialKind;
