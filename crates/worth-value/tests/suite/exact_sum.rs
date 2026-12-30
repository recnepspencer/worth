use worth_value::{
    decode_admitted, encode_column, DecodeBudget, Error, ExactSum, Reduced, WorthSummary,
};

type Sum = ExactSum<u8>;

#[test]
fn signed_cancellation_survives_every_bracketing() {
    let source = include_str!("../../../../proofs/lean/relational/Reduction.lean");
    let vector: Vec<i128> = source
        .split_once("def signed_vector : List Int := [")
        .unwrap()
        .1
        .split_once(']')
        .unwrap()
        .0
        .split(',')
        .map(|v| v.trim().parse().unwrap())
        .collect();
    let [a, b, c, expected] = vector[..] else {
        panic!("signed vector")
    };
    let [a, b, c] = [a, b, c].map(|n| Sum::of(i64::try_from(n).unwrap()));
    let left = a.combine(&b).combine(&c);
    assert_eq!(left.total(), Some((3, expected)));
    assert_eq!(left, a.combine(&b.combine(&c)));
    assert_eq!(
        Sum::of(i64::MIN).combine(&Sum::of(i64::MAX)).total(),
        Some((2, -1))
    );
}

#[test]
fn count_alone_overflows_and_impossible_wire_sums_are_refused() {
    for endpoint in [i64::MIN, i64::MAX] {
        let leaf = Sum::of(endpoint);
        let mut full = Sum::empty();
        for _ in 0..64 {
            full = full.combine(&full).combine(&leaf);
        }
        assert_eq!(
            full.total(),
            Some((u64::MAX, i128::from(u64::MAX) * i128::from(endpoint)))
        );
        assert_eq!(encode_column(&full).unwrap().decode().unwrap(), full);
        let overflow = full.combine(&Sum::of(0));
        assert_eq!(overflow.total(), None);
        assert_eq!(leaf.combine(&overflow), overflow);
        assert_eq!(overflow.combine(&leaf), overflow);
        assert_eq!(
            encode_column(&overflow).unwrap().decode().unwrap(),
            overflow
        );

        let mut bytes = encode_column(&leaf).unwrap().into_vec();
        let outside = i128::from(endpoint) + i128::from(endpoint.signum());
        bytes[17..].copy_from_slice(&outside.to_le_bytes());
        assert!(matches!(
            decode_admitted::<Sum>(&bytes, DecodeBudget::STORED),
            Err(Error::NonCanonical { .. })
        ));
    }
}

#[test]
fn stored_sums_cannot_change_units() {
    let cents = encode_column(&Sum::of(20)).unwrap();
    assert!(matches!(
        decode_admitted::<ExactSum<u16>>(cents.as_bytes(), DecodeBudget::STORED),
        Err(Error::FingerprintMismatch { .. })
    ));
}

#[test]
fn withheld_absorbs_on_either_side_and_has_no_payload() {
    let hidden = Reduced::<Sum>::Undisclosed;
    let shown = Reduced::Complete(Sum::of(7));
    assert_eq!(shown.combine(&hidden), hidden);
    assert_eq!(hidden.combine(&shown), hidden);
    assert_eq!(encode_column(&hidden).unwrap().as_bytes().len(), 9);
    for answer in [hidden, shown] {
        assert_eq!(encode_column(&answer).unwrap().decode().unwrap(), answer);
    }
}
