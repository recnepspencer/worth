//! Exact numbers, floats and civil dates keep one representation per value.
use worth_value::{BigInt, CanonicalF32, CanonicalF64, CivilDate, Decimal, Error, Timestamp};

#[test]
fn decimals_normalize_and_order_numerically() {
    let parse = |text: &str| text.parse::<Decimal>().unwrap();
    assert_eq!(parse("1.500"), Decimal::new(15, 1).unwrap());
    assert_eq!(parse("-0.000"), Decimal::ZERO);
    assert_eq!(parse("12.340").to_string(), "12.34");
    assert!(
        parse("-1.5") < parse("-1.25")
            && parse("-1.25") < parse("0.1")
            && parse("0.1") < parse("2")
    );
    assert!(matches!(Decimal::new(1, 19), Err(Error::OutOfRange { .. })));
    assert!(Decimal::new(10i128.pow(38), 0).is_err(), "39 digits");
}

#[test]
fn big_integers_admit_only_canonical_limbs() {
    for value in [0, 1, -1, i128::MAX, i128::MIN, 1 << 64] {
        let big = BigInt::from_i128(value);
        assert_eq!(big.to_i128(), Some(value));
        assert_eq!(
            BigInt::from_limbs(big.is_negative(), big.limbs().to_vec()),
            Ok(big)
        );
    }
    assert!(matches!(
        BigInt::from_limbs(false, vec![1, 0]),
        Err(Error::NonCanonical { .. })
    ));
    assert!(matches!(
        BigInt::from_limbs(true, vec![]),
        Err(Error::NonCanonical { .. })
    ));
    assert_eq!(
        BigInt::from_limbs(false, vec![0, 0, 0, 0, 1])
            .unwrap()
            .to_i128(),
        None
    );
}

#[test]
fn civil_dates_convert_between_days_and_calendar_fields() {
    let leap = CivilDate::from_ymd(2024, 2, 29).unwrap();
    assert_eq!(leap.to_ymd(), (2024, 2, 29));
    assert_eq!(leap.add_days(1).unwrap().to_ymd(), (2024, 3, 1));
    assert_eq!(
        CivilDate::from_days_since_unix_epoch(0).to_ymd(),
        (1970, 1, 1)
    );
    assert_eq!(
        "2023-12-31".parse::<CivilDate>().unwrap().to_string(),
        "2023-12-31"
    );
    assert!(CivilDate::from_ymd(2023, 2, 29).is_err());
    assert!("2023-1-05".parse::<CivilDate>().is_err());
    let noon = leap.start_of_day_utc().unwrap().unix_micros() + 12 * 3_600_000_000;
    assert_eq!(Timestamp::from_unix_micros(noon).utc_date(), leap);
    assert_eq!(
        Timestamp::from_unix_micros(-1).utc_date().to_ymd(),
        (1969, 12, 31)
    );
}

#[test]
fn stored_floats_have_one_zero_and_reject_nonfinite_values() {
    for invalid in [f64::NEG_INFINITY, f64::INFINITY, f64::NAN, -f64::NAN] {
        assert!(matches!(
            CanonicalF64::from_f64(invalid),
            Err(Error::OutOfRange { .. })
        ));
    }
    assert_eq!(CanonicalF64::from_f64(-0.0).unwrap().bits(), 0);
    let wide = [-1.0, 0.0, 1.0].map(|v| CanonicalF64::from_f64(v).unwrap());
    assert!(wide.windows(2).all(|pair| pair[0] < pair[1]));
}

#[test]
fn binary32_orders_nan_last() {
    let narrow: Vec<_> = [
        f32::NEG_INFINITY,
        -1.0,
        -0.0,
        0.0,
        1.0,
        f32::INFINITY,
        f32::NAN,
    ]
    .map(CanonicalF32::from_f32)
    .to_vec();
    assert!(
        narrow.windows(2).all(|pair| pair[0] < pair[1]),
        "{narrow:?}"
    );
}

#[test]
fn unsigned_index_keys_preserve_scalar_order_across_zero() {
    let times = [i64::MIN, -1, 0, 1, i64::MAX].map(Timestamp::from_unix_micros);
    let ranks = times.map(Timestamp::sort_rank);
    assert!(ranks.windows(2).all(|pair| pair[0] < pair[1]));
    assert_eq!(ranks.map(Timestamp::from_sort_rank), times);
    let floats = [
        -f64::MAX,
        -1.0,
        -f64::MIN_POSITIVE,
        0.0,
        f64::MIN_POSITIVE,
        1.0,
        f64::MAX,
    ]
    .map(|v| CanonicalF64::from_f64(v).unwrap());
    assert!(floats
        .map(CanonicalF64::sort_rank)
        .windows(2)
        .all(|pair| pair[0] < pair[1]));
    assert_eq!(
        CanonicalF64::from_f64(-0.0).unwrap().sort_rank(),
        CanonicalF64::ZERO.sort_rank()
    );
}
