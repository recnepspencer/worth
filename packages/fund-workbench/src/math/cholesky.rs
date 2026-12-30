//! Covariance matrices and their Cholesky factor.
use super::error::MathError;

/// The most risk factors one question may correlate.
pub const MAX_FACTORS: usize = 32;

/// A symmetric, positive definite covariance matrix of annual relative
/// factor moves. Construction factorizes it, so a value of this type can
/// always be simulated.
#[derive(Clone, Debug)]
pub struct CovarianceMatrix {
    rows: Vec<Vec<f64>>,
    factor: Vec<FactorRow>,
}

/// One row of the lower triangular `L` in `L * transpose(L) = covariance`.
#[derive(Clone, Debug)]
struct FactorRow {
    below: Vec<f64>,
    diagonal: f64,
}

impl CovarianceMatrix {
    /// Refuses a matrix that is not square, finite, exactly symmetric and
    /// positive definite. It is never repaired.
    pub fn new(rows: Vec<Vec<f64>>) -> Result<Self, MathError> {
        check_shape(&rows, rows.len())?;
        check_symmetric(&rows)?;
        let factor = factorize(&rows)?;
        Ok(Self { rows, factor })
    }

    /// The covariance of factors with these annual volatilities (`0.20` is
    /// 20%) and correlations.
    pub fn from_correlation(
        volatilities: &[f64],
        correlation: &[Vec<f64>],
    ) -> Result<Self, MathError> {
        check_shape(correlation, volatilities.len())?;
        if volatilities.iter().any(|v| !v.is_finite()) {
            return Err(MathError::NonFinite);
        }
        let mut rows = Vec::with_capacity(correlation.len());
        for (i, (row, vol_i)) in correlation.iter().zip(volatilities).enumerate() {
            let diagonal = row.get(i).copied();
            if *vol_i < 0.0 || diagonal != Some(1.0) || row.iter().any(|rho| rho.abs() > 1.0) {
                return Err(MathError::NotACorrelation);
            }
            // The volatilities multiply first, so a symmetric correlation
            // gives an exactly symmetric covariance.
            let scaled = row.iter().zip(volatilities);
            rows.push(scaled.map(|(rho, vol_j)| (vol_i * vol_j) * rho).collect());
        }
        Self::new(rows)
    }

    pub fn factor_count(&self) -> usize {
        self.rows.len()
    }

    /// `L`, each row padded with zeros above the diagonal.
    pub fn lower_factor(&self) -> Vec<Vec<f64>> {
        let pad = |row: &FactorRow| {
            let mut full = row.below.clone();
            full.push(row.diagonal);
            full.resize(self.factor.len(), 0.0);
            full
        };
        self.factor.iter().map(pad).collect()
    }

    pub(super) fn entries(&self) -> impl Iterator<Item = f64> + '_ {
        self.rows.iter().flatten().copied()
    }

    /// Turn independent standard normals into one correlated annual move per
    /// factor.
    pub(super) fn correlate<'a>(&'a self, normals: &'a [f64]) -> impl Iterator<Item = f64> + 'a {
        self.factor.iter().zip(normals).map(move |(row, own)| {
            // `below` ends before this row's own normal.
            let shared: f64 = row.below.iter().zip(normals).map(|(l, z)| l * z).sum();
            shared + row.diagonal * own
        })
    }
}

fn check_shape(rows: &[Vec<f64>], expected: usize) -> Result<(), MathError> {
    if !(1..=MAX_FACTORS).contains(&expected) {
        return Err(MathError::FactorCount { found: expected });
    }
    for found in std::iter::once(rows.len()).chain(rows.iter().map(Vec::len)) {
        if found != expected {
            return Err(MathError::DimensionMismatch { expected, found });
        }
    }
    if rows.iter().flatten().any(|entry| !entry.is_finite()) {
        return Err(MathError::NonFinite);
    }
    Ok(())
}

fn check_symmetric(rows: &[Vec<f64>]) -> Result<(), MathError> {
    for (i, row) in rows.iter().enumerate() {
        for (j, (entry, mirrored)) in row.iter().zip(rows).enumerate() {
            if mirrored.get(i) != Some(entry) {
                return Err(MathError::NotSymmetric { row: i, column: j });
            }
        }
    }
    Ok(())
}

/// Row by row Cholesky. A pivot within rounding of zero is refused: past it
/// the factor would be made of rounding error.
fn factorize(rows: &[Vec<f64>]) -> Result<Vec<FactorRow>, MathError> {
    let mut factor: Vec<FactorRow> = Vec::with_capacity(rows.len());
    let mut size = 0.0;
    for (i, row) in rows.iter().enumerate() {
        size += 1.0;
        let mut below: Vec<f64> = Vec::with_capacity(i);
        // `factor` holds the rows before this one, so this walks columns j < i.
        for (above, entry) in factor.iter().zip(row) {
            let dot: f64 = below.iter().zip(&above.below).map(|(a, b)| a * b).sum();
            below.push((entry - dot) / above.diagonal);
        }
        let variance = row.get(i).copied().ok_or(MathError::DimensionMismatch {
            expected: rows.len(),
            found: row.len(),
        })?;
        let explained: f64 = below.iter().map(|l| l * l).sum();
        let pivot = variance - explained;
        if pivot.is_nan() || pivot <= variance.abs() * size * f64::EPSILON {
            return Err(MathError::NotPositiveDefinite { pivot: i });
        }
        factor.push(FactorRow {
            below,
            diagonal: pivot.sqrt(),
        });
    }
    Ok(factor)
}
