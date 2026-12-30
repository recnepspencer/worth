//! Why the desk's arithmetic refused.
use std::fmt;

use super::money::Currency;

/// A refused question, a refused slice frame or a refused answer. Nothing is
/// clamped, saturated or guessed on the way to one.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MathError {
    /// The exact result does not fit its integer type.
    Overflow,
    /// A number is NaN or infinite.
    NonFinite,
    /// An exchange rate is not positive, or a currency's rate to itself is not one.
    InvalidRate,
    /// Amounts in two currencies met without a rate between them.
    CurrencyMismatch { expected: Currency, found: Currency },
    /// A vector or matrix row does not have one entry per factor.
    DimensionMismatch { expected: usize, found: usize },
    /// The factor count is outside `1..=MAX_FACTORS`.
    FactorCount { found: usize },
    /// The matrix differs from its transpose at this entry.
    NotSymmetric { row: usize, column: usize },
    /// A correlation matrix has a diagonal other than one or an entry past
    /// one, or a volatility is negative.
    NotACorrelation,
    /// The factorization met a pivot that is not positive beyond rounding.
    NotPositiveDefinite { pivot: usize },
    /// The path count is outside `1..=MAX_PATHS`.
    PathCount { found: u32 },
    /// The horizon is zero days.
    EmptyHorizon,
    /// The bucket count is outside `1..=MAX_BUCKETS`, or exceeds the paths.
    BucketCount { found: u32 },

    /// A slice frame is longer than the caller agreed to decode.
    DecodeLimit { limit: usize, found: usize },
    /// A slice frame ends early.
    Truncated { found: usize },
    /// Bytes follow a complete slice frame.
    TrailingBytes { found: usize },
    /// The bytes are not a slice frame.
    NotASlice,
    /// The frame's version is not the one this build reads.
    UnsupportedVersion { found: u16 },
    /// A slice's digest does not match its contents.
    SliceDigest { bucket: u32 },

    /// A slice or summary answers another question.
    WrongQuestion,
    /// The answer does not hold one slice per bucket.
    SliceCount { expected: u32, found: usize },
    /// The slice at this position is keyed for another horizon or bucket.
    SliceKey { expected: u32, found: u32 },
    /// A slice does not hold exactly its bucket's share of the paths.
    BucketPaths { bucket: u32 },
    /// A slice's bounds, total and mean cannot describe one set of losses.
    BucketLosses { bucket: u32 },
    /// A bucket's losses begin below the end of the bucket before it.
    BucketOrder { bucket: u32 },
    /// The slices do not add up to the summary's total loss.
    TotalLoss,
    /// The mean PnL is not the total loss over the paths.
    MeanPnl,
    /// Not `0 <= VaR 95 <= VaR 99 <= ES 99`.
    RiskOrder,
    /// A VaR is outside the bucket that holds its rank.
    VarOutsideBucket,
    /// The expected shortfall is not a mean the tail's slices allow.
    ShortfallOutsideTail,
    /// The sensitivities do not restate the question's exposures or do not
    /// add up to the risk they explain.
    Sensitivities,
}

impl fmt::Display for MathError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Overflow => write!(f, "the exact result does not fit"),
            Self::NonFinite => write!(f, "a number is NaN or infinite"),
            Self::InvalidRate => write!(f, "the exchange rate is not valid for its currencies"),
            Self::CurrencyMismatch { expected, found } => {
                write!(f, "expected an amount in {expected:?}, found {found:?}")
            }
            Self::DimensionMismatch { expected, found } => {
                write!(f, "expected {expected} factors, found {found}")
            }
            Self::FactorCount { found } => write!(f, "{found} risk factors are out of range"),
            Self::NotSymmetric { row, column } => {
                write!(f, "the matrix is not symmetric at ({row}, {column})")
            }
            Self::NotACorrelation => write!(f, "the volatilities or correlations are not valid"),
            Self::NotPositiveDefinite { pivot } => {
                write!(f, "the matrix is not positive definite at pivot {pivot}")
            }
            Self::PathCount { found } => write!(f, "{found} paths are out of range"),
            Self::EmptyHorizon => write!(f, "the horizon is zero days"),
            Self::BucketCount { found } => write!(f, "{found} buckets are out of range"),
            Self::DecodeLimit { limit, found } => {
                write!(f, "a frame of {found} bytes exceeds the limit of {limit}")
            }
            Self::Truncated { found } => write!(f, "the slice frame ends after {found} bytes"),
            Self::TrailingBytes { found } => write!(f, "{found} bytes follow the slice frame"),
            Self::NotASlice => write!(f, "the bytes are not a slice frame"),
            Self::UnsupportedVersion { found } => {
                write!(f, "slice frame version {found} is not supported")
            }
            Self::SliceDigest { bucket } => {
                write!(f, "slice {bucket} does not match its digest")
            }
            Self::WrongQuestion => write!(f, "the answer belongs to another question"),
            Self::SliceCount { expected, found } => {
                write!(f, "expected {expected} slices, found {found}")
            }
            Self::SliceKey { expected, found } => {
                write!(
                    f,
                    "expected the slice of bucket {expected}, found bucket {found}"
                )
            }
            Self::BucketPaths { bucket } => write!(f, "slice {bucket} has the wrong path count"),
            Self::BucketLosses { bucket } => {
                write!(f, "slice {bucket} has inconsistent loss figures")
            }
            Self::BucketOrder { bucket } => {
                write!(f, "slice {bucket} begins below the slice before it")
            }
            Self::TotalLoss => write!(f, "the slices do not add up to the total loss"),
            Self::MeanPnl => write!(f, "the mean PnL does not follow from the total loss"),
            Self::RiskOrder => write!(f, "the VaR and expected shortfall are out of order"),
            Self::VarOutsideBucket => write!(f, "a VaR is outside the bucket holding its rank"),
            Self::ShortfallOutsideTail => {
                write!(f, "the expected shortfall does not follow from the tail")
            }
            Self::Sensitivities => write!(f, "the sensitivities do not explain the risk"),
        }
    }
}

impl std::error::Error for MathError {}
