//! What an environment fork is isolated from, independent of any runtime.

mod effect_scope;
mod isolation;

pub use effect_scope::ForkEffectScope;
pub use isolation::{
    EnvironmentIsolation, EnvironmentPosture, ForkPrincipalPolicy, OutboundDecision,
    OutboundPosture,
};
