//! Progress of the original attached-Home root bootstrap.
use super::{PerformedRuntimeWorldBootstrap, RuntimeWorldBootstrapNoEffectCause};
#[derive(Debug)]
pub enum WorldDurableBootstrapRefusal {
    NotHomeBound,
    NoPendingBootstrap,
    Preparation(RuntimeWorldBootstrapNoEffectCause),
    Native(worth_relational::facade::branch::RelationalRecordedComponentRefusal),
    AuthoredSignalRequired,
    SignalSource(Box<worth_signal::facade::durability::SignalDurableSourceDenial>),
    BridgeBaseline(worth_runtime_bridge::facade::RuntimeWorldBaselineRefusal),
    Medium(crate::durability::WorldDurableMediumDenial),
}
#[derive(Debug)]
pub enum WorldDurableBootstrapOutcome {
    Performed(PerformedRuntimeWorldBootstrap),
    Pending,
    EvidenceRequired,
    Indeterminate,
    Refused(WorldDurableBootstrapRefusal),
    /// Selection is durable; the same pre-install bundle remains retained.
    RecoveryRequired(WorldDurableBootstrapRefusal),
}

use worth_execution::report::Disposition::{CorrectInput, Final, Reauthorize};

crate::denial_report::world_denial_report!(WorldDurableBootstrapRefusal, "durable_bootstrap", {
    Self::NotHomeBound => (
        "not_home_bound",
        "Durable bootstrap requires an attached Home.",
        (InvalidInput, CorrectInput)
    ),
    Self::NoPendingBootstrap => (
        "no_pending_bootstrap",
        "The Home has no accepted bootstrap to resume.",
        (NotFound, Final)
    ),
    Self::Preparation(cause) => ("preparation", "The World could not prepare bootstrap.", (from cause)),
    Self::Native(cause) => (
        "native",
        "The Relational owner refused the bootstrap component.",
        (via crate::denial_report::recorded_component(cause))
    ),
    Self::AuthoredSignalRequired => (
        "authored_signal_required",
        "Durable bootstrap requires an authored Signal source.",
        (Authorization, Reauthorize)
    ),
    Self::SignalSource(cause) => (
        "signal_source",
        "The Signal owner refused the bootstrap source.",
        (via crate::denial_report::signal_source(cause))
    ),
    Self::BridgeBaseline(cause) => (
        "bridge_baseline",
        "The Bridge owner refused the bootstrap baseline.",
        (via crate::denial_report::bridge_baseline(cause))
    ),
    Self::Medium(cause) => ("medium", "The durable medium refused bootstrap.", (from cause)),
});
