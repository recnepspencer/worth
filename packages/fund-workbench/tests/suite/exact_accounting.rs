//! Ledger arithmetic is exact, rounds once to even, and refuses overflow.
use fund_workbench::{
    convert_fx, mark_to_market, Bps, Cents, Currency, FxMicros, FxRate, Lots, MathError, Money,
};

use super::books::Outcome;
use Currency::{Eur, Gbp, Jpy, Usd};

fn money(amount: i64, currency: Currency) -> Money {
    Money {
        amount: Cents(amount),
        currency,
    }
}

fn rate(base: Currency, quote: Currency, micros: i64) -> Result<FxRate, MathError> {
    FxRate::new(base, quote, FxMicros::new(micros)?)
}

#[test]
fn conversion_rounds_half_to_even_on_both_sides_of_zero() -> Outcome {
    // At 0.5 every odd amount is a tie.
    let half = rate(Eur, Usd, 500_000)?;
    for (amount, expected) in [(1, 0), (3, 2), (5, 2), (7, 4), (-1, 0), (-3, -2), (-5, -2)] {
        assert_eq!(convert_fx(money(amount, Eur), half)?, money(expected, Usd));
    }
    // A millionth either side of the tie is not a tie.
    assert_eq!(
        convert_fx(money(1, Eur), rate(Eur, Usd, 500_001)?)?,
        money(1, Usd)
    );
    assert_eq!(
        convert_fx(money(3, Eur), rate(Eur, Usd, 499_999)?)?,
        money(1, Usd)
    );
    Ok(())
}

#[test]
fn yen_have_no_minor_unit() -> Outcome {
    // $100.00 at 150.25 yen a dollar is 15,025 yen, not 1,502,500.
    let to_yen = rate(Usd, Jpy, 150_250_000)?;
    assert_eq!(convert_fx(money(10_000, Usd), to_yen)?, money(15_025, Jpy));
    // 15,025 yen at 0.006656 dollars a yen is $100.0064.
    let to_dollars = rate(Jpy, Usd, 6_656)?;
    assert_eq!(
        convert_fx(money(15_025, Jpy), to_dollars)?,
        money(10_001, Usd)
    );
    Ok(())
}

#[test]
fn converted_ledgers_conserve_value_to_half_a_unit_an_entry() -> Outcome {
    // Entries that net to zero in their own currency, converted one by one.
    // In exact i128 units of 10^-6 cents, each entry's error is its own
    // rounding, so the totals differ by the sum of the errors and no more.
    let micros = 1_087_345;
    let fx = rate(Gbp, Usd, micros)?;
    let legs = (1..=1_000_i64).map(|n| n * 7_919 + n * n);
    let entries: Vec<i64> = legs.flat_map(|leg| [leg, -leg]).collect();
    let mut exact = 0_i128;
    let mut booked = 0_i128;
    for entry in entries {
        let converted = convert_fx(money(entry, Gbp), fx)?.amount.0;
        let owed = i128::from(entry) * i128::from(micros);
        let error = i128::from(converted) * 1_000_000 - owed;
        assert!(error.abs() <= 500_000, "{entry} was off by {error}");
        exact += owed;
        booked += i128::from(converted);
    }
    // Rounding to even is symmetric, so opposite legs still cancel.
    assert_eq!((exact, booked), (0, 0));
    Ok(())
}

#[test]
fn a_mark_rounds_once_however_large_the_notional() -> Outcome {
    // 3 lots at 0.33 EUR and 1.50 is 1.485 USD: a tie at the last step only.
    let fx = rate(Eur, Usd, 1_500_000)?;
    assert_eq!(
        mark_to_market(Lots(3), money(33, Eur), fx)?,
        money(148, Usd)
    );
    assert_eq!(
        mark_to_market(Lots(-3), money(33, Eur), fx)?,
        money(-148, Usd)
    );
    // The notional passes i64 but the mark does not: 10^13 lots at 10^7 yen
    // is 10^20 yen, or 10^18 cents at 0.0001 dollars a yen.
    let tiny = rate(Jpy, Usd, 100)?;
    let marked = mark_to_market(Lots(10_000_000_000_000), money(10_000_000, Jpy), tiny)?;
    assert_eq!(marked, money(1_000_000_000_000_000_000, Usd));
    Ok(())
}

#[test]
fn splitting_a_position_conserves_its_mark_at_par() -> Outcome {
    let par = FxRate::identity(Usd);
    let price = money(12_345, Usd);
    let whole = mark_to_market(Lots(1_000), price, par)?;
    let parts = mark_to_market(Lots(337), price, par)?.checked_add(mark_to_market(
        Lots(663),
        price,
        par,
    )?)?;
    assert_eq!(whole, parts);
    assert_eq!(whole.amount, price.amount.checked_mul(Lots(1_000))?);
    Ok(())
}

#[test]
fn a_share_in_basis_points_rounds_half_to_even() -> Outcome {
    // 25 bp of $10.00 is 2.5 cents and of $14.00 is 3.5 cents.
    assert_eq!(Cents(1_000).checked_bps(Bps(25))?, Cents(2));
    assert_eq!(Cents(1_400).checked_bps(Bps(25))?, Cents(4));
    assert_eq!(Cents(i64::MIN).checked_bps(Bps(10_000))?, Cents(i64::MIN));
    assert_eq!(
        Cents(i64::MAX).checked_bps(Bps(10_001)),
        Err(MathError::Overflow)
    );
    Ok(())
}

#[test]
fn every_operation_refuses_to_leave_i64() -> Outcome {
    const OVERFLOW: MathError = MathError::Overflow;
    let (min, max) = (Cents(i64::MIN), Cents(i64::MAX));
    assert_eq!(max.checked_add(Cents(1)), Err(OVERFLOW));
    assert_eq!(min.checked_sub(Cents(1)), Err(OVERFLOW));
    assert_eq!(Cents(0).checked_sub(min), Err(OVERFLOW));
    assert_eq!(min.checked_mul(Lots(-1)), Err(OVERFLOW));
    assert_eq!(Lots(i64::MAX).checked_add(Lots(1)), Err(OVERFLOW));
    assert_eq!(Lots(i64::MIN).checked_sub(Lots(1)), Err(OVERFLOW));
    // The extremes themselves convert exactly.
    let par = FxRate::identity(Usd);
    for extreme in [i64::MIN, i64::MAX] {
        let amount = money(extreme, Usd);
        assert_eq!(convert_fx(amount, par)?, amount);
        let above_par = rate(Eur, Usd, 1_000_001)?;
        assert_eq!(convert_fx(money(extreme, Eur), above_par), Err(OVERFLOW));
        // Here even the i128 product overflows.
        let steep = rate(Eur, Usd, i64::MAX)?;
        let mark = mark_to_market(Lots(extreme), money(i64::MAX, Eur), steep);
        assert_eq!(mark, Err(OVERFLOW));
    }
    Ok(())
}

#[test]
fn currencies_never_mix_without_a_rate() -> Outcome {
    let mixed = Err(MathError::CurrencyMismatch {
        expected: Usd,
        found: Eur,
    });
    assert_eq!(money(1, Usd).checked_add(money(1, Eur)), mixed);
    assert_eq!(money(1, Usd).checked_sub(money(1, Eur)), mixed);
    let from_usd = rate(Usd, Gbp, 800_000)?;
    assert_eq!(convert_fx(money(1, Eur), from_usd), mixed);
    assert_eq!(mark_to_market(Lots(1), money(1, Eur), from_usd), mixed);
    Ok(())
}

#[test]
fn a_rate_is_positive_and_one_between_equal_currencies() {
    for micros in [0, -1, i64::MIN] {
        assert_eq!(FxMicros::new(micros), Err(MathError::InvalidRate));
    }
    assert_eq!(rate(Usd, Usd, 1_000_001), Err(MathError::InvalidRate));
    assert_eq!(rate(Usd, Usd, 1_000_000), Ok(FxRate::identity(Usd)));
}
