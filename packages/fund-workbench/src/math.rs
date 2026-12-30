//! The desk's pure arithmetic: exact ledgers, the simulation and the check
//! of its answers. Nothing here reads a clock, a home or the environment.

mod admit;
mod cholesky;
mod digest;
mod error;
mod gaussian;
mod money;
mod monte_carlo;
mod number;
mod slices;

pub use admit::{verify_var_result, AdmissionError};
pub use cholesky::{CovarianceMatrix, MAX_FACTORS};
pub use error::MathError;
pub use money::{convert_fx, mark_to_market, Bps, Cents, Currency, FxMicros, FxRate, Lots, Money};
pub use monte_carlo::{
    compute_monte_carlo_var, simulate_var, ExposureVector, FactorSensitivity, VarInput, VarResult,
    VarSpec, VarSummary, MAX_PATHS,
};
pub(crate) use number::div_half_even;
pub use slices::{decode_slice, encode_slice, VarScenarioSlice, MAX_BUCKETS, SLICE_BYTES};
