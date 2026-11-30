//! What an environment fork is isolated from, independent of any runtime.

mod isolation;

pub use isolation::{
    EnvironmentIsolation, EnvironmentPosture, ForkPrincipalPolicy, OutboundDecision,
    OutboundPosture,
};
