//! The Cholesky factor, and the matrices that have none.
use fund_workbench::{CovarianceMatrix, MathError, MAX_FACTORS};

use super::books::Outcome;

fn refusal(rows: &[&[f64]]) -> Option<MathError> {
    let rows = rows.iter().map(|row| row.to_vec()).collect();
    CovarianceMatrix::new(rows).err()
}

#[test]
fn the_factor_of_a_known_matrix_is_exact() -> Outcome {
    // The textbook example, whose factor is all integers.
    let matrix = CovarianceMatrix::new(vec![
        vec![4.0, 12.0, -16.0],
        vec![12.0, 37.0, -43.0],
        vec![-16.0, -43.0, 98.0],
    ])?;
    let expected = [[2.0, 0.0, 0.0], [6.0, 1.0, 0.0], [-8.0, 5.0, 3.0]];
    assert_eq!(matrix.lower_factor(), expected);
    Ok(())
}

#[test]
fn the_factor_times_its_transpose_restores_the_largest_matrix() -> Outcome {
    // Correlation 0.9^|i - j|, positive definite at every size.
    let power = |i: usize, j: usize| std::iter::repeat_n(0.9_f64, i.abs_diff(j)).product();
    let row = |i| (0..MAX_FACTORS).map(|j| power(i, j)).collect();
    let rows: Vec<Vec<f64>> = (0..MAX_FACTORS).map(row).collect();
    let factor = CovarianceMatrix::new(rows.clone())?.lower_factor();
    for (row, left) in rows.iter().zip(&factor) {
        for (entry, right) in row.iter().zip(&factor) {
            let product: f64 = left.iter().zip(right).map(|(a, b)| a * b).sum();
            assert!((product - entry).abs() < 1e-14, "{product} is not {entry}");
        }
    }
    Ok(())
}

#[test]
fn a_matrix_that_is_not_positive_definite_is_refused() {
    let not_at = |pivot| Some(MathError::NotPositiveDefinite { pivot });
    // Each pair is a possible correlation, but not all three together.
    let impossible: [&[f64]; 3] = [&[1.0, 0.9, -0.9], &[0.9, 1.0, 0.9], &[-0.9, 0.9, 1.0]];
    assert_eq!(refusal(&impossible), not_at(2));
    // Singular: the second factor is the first.
    assert_eq!(refusal(&[&[1.0, 1.0], &[1.0, 1.0]]), not_at(1));
    // Singular, but rounding leaves a pivot of a few 1e-18 above zero.
    let rounded: [&[f64]; 2] = [&[0.01, 0.03], &[0.03, 0.09 + 1e-17]];
    assert_eq!(refusal(&rounded), not_at(1));
    assert_eq!(refusal(&[&[0.0]]), not_at(0));
    assert_eq!(refusal(&[&[-1.0]]), not_at(0));
}

#[test]
fn a_matrix_that_differs_from_its_transpose_is_refused() {
    assert_eq!(
        refusal(&[&[1.0, 0.5], &[0.5 + f64::EPSILON, 1.0]]),
        Some(MathError::NotSymmetric { row: 0, column: 1 })
    );
}

#[test]
fn nan_and_infinite_entries_are_refused() {
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(refusal(&[&[bad]]), Some(MathError::NonFinite));
        assert_eq!(
            refusal(&[&[1.0, bad], &[bad, 1.0]]),
            Some(MathError::NonFinite)
        );
        assert_eq!(
            CovarianceMatrix::from_correlation(&[bad], &[vec![1.0]]).err(),
            Some(MathError::NonFinite)
        );
    }
}

#[test]
fn a_matrix_of_the_wrong_shape_is_refused() {
    let ragged: [&[f64]; 2] = [&[1.0, 0.0], &[0.0]];
    assert_eq!(
        refusal(&ragged),
        Some(MathError::DimensionMismatch {
            expected: 2,
            found: 1
        })
    );
    assert_eq!(refusal(&[]), Some(MathError::FactorCount { found: 0 }));
    let row = vec![0.0; MAX_FACTORS + 1];
    assert_eq!(
        CovarianceMatrix::new(vec![row; MAX_FACTORS + 1]).err(),
        Some(MathError::FactorCount { found: 33 })
    );
}

#[test]
fn volatilities_and_correlations_must_be_possible() {
    let refused = |volatility: f64, diagonal: f64, rho: f64| {
        let correlation = [vec![diagonal, rho], vec![rho, 1.0]];
        CovarianceMatrix::from_correlation(&[volatility, 0.1], &correlation).err()
    };
    assert_eq!(refused(0.2, 1.0, 0.5), None);
    assert_eq!(refused(-0.2, 1.0, 0.5), Some(MathError::NotACorrelation));
    assert_eq!(refused(0.2, 0.9, 0.5), Some(MathError::NotACorrelation));
    assert_eq!(refused(0.2, 1.0, 1.5), Some(MathError::NotACorrelation));
}
