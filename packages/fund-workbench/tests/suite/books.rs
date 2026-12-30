//! Portfolios and plain-number helpers the tests share.
use std::error::Error;

use fund_workbench::{CovarianceMatrix, ExposureVector, VarInput, VarSpec};

pub type Outcome = Result<(), Box<dyn Error>>;

/// Three correlated factors at 20%, 12% and 30% annual volatility.
pub fn three_factors() -> Result<CovarianceMatrix, Box<dyn Error>> {
    let correlation = [
        vec![1.0, 0.6, -0.3],
        vec![0.6, 1.0, 0.1],
        vec![-0.3, 0.1, 1.0],
    ];
    Ok(CovarianceMatrix::from_correlation(
        &[0.20, 0.12, 0.30],
        &correlation,
    )?)
}

/// Two books that net to deltas of $1.5m, -$700k and $400k, with gamma.
pub fn three_factor_spec(paths: u32, bucket_count: u32) -> Result<VarSpec, Box<dyn Error>> {
    Ok(VarSpec {
        covariance: three_factors()?,
        exposures: vec![
            ExposureVector {
                delta_cents: vec![100_000_000, -90_000_000, 40_000_000],
                gamma_cents: vec![-300_000_000, 0, 50_000_000],
            },
            ExposureVector {
                delta_cents: vec![50_000_000, 20_000_000, 0],
                gamma_cents: vec![0, 80_000_000, 0],
            },
        ],
        paths,
        horizon_days: 10,
        seed: 42,
        bucket_count,
    })
}

/// One factor at `volatility`, over a full year.
pub fn one_factor(
    volatility: f64,
    delta: i64,
    gamma: i64,
    paths: u32,
    seed: u64,
) -> Result<VarInput, Box<dyn Error>> {
    Ok(VarInput::new(VarSpec {
        covariance: CovarianceMatrix::from_correlation(&[volatility], &[vec![1.0]])?,
        exposures: vec![ExposureVector {
            delta_cents: vec![delta],
            gamma_cents: vec![gamma],
        }],
        paths,
        horizon_days: 252,
        seed,
        bucket_count: 1,
    })?)
}

/// The exact value of an integer below 2^53.
pub fn real(value: i64) -> Result<f64, Box<dyn Error>> {
    const BILLION: i64 = 1_000_000_000;
    let high = i32::try_from(value / BILLION)?;
    let low = i32::try_from(value % BILLION)?;
    Ok(f64::from(high) * 1e9 + f64::from(low))
}

/// `|found / expected - 1|`.
pub fn relative_error(found: i64, expected: f64) -> Result<f64, Box<dyn Error>> {
    Ok((real(found)? / expected - 1.0).abs())
}
