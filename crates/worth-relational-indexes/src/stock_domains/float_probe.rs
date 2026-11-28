//! Version 1 little-endian finite binary64 box corners, minimum then maximum.
use super::AxisBounds;
use worth_foundational::facade::{
    BinaryValueWriter, CanonicalF64, FiniteCanonicalF64, ValueCodecDenial, ValueDecodeAdmission,
};

pub fn encode_f64_box<const D: usize>(
    (min, max): AxisBounds<CanonicalF64, D>,
    writer: &mut dyn BinaryValueWriter,
) -> Result<(), ValueCodecDenial> {
    fn admit(c: CanonicalF64) -> Result<FiniteCanonicalF64, ValueCodecDenial> {
        FiniteCanonicalF64::from_f64(c.as_f64()).ok_or(ValueCodecDenial::NonCanonical)
    }
    // Validate both corners before the first writer effect.
    for c in min.into_iter().chain(max) {
        admit(c)?;
    }
    writer.write(&[1])?;
    for c in min.into_iter().chain(max) {
        let bits = FiniteCanonicalF64::normalize_zero_bits(c.bits());
        writer.write(&bits.to_le_bytes())?;
    }
    Ok(())
}

pub fn decode_f64_box<const D: usize>(
    bytes: &[u8],
    admission: &mut ValueDecodeAdmission<'_>,
) -> Result<AxisBounds<CanonicalF64, D>, ValueCodecDenial> {
    let expected = D
        .checked_mul(16)
        .and_then(|n| n.checked_add(1))
        .ok_or(ValueCodecDenial::Malformed)?;
    admission.admit(expected, 0)?;
    let Some((&version, payload)) = bytes.split_first() else {
        return Err(ValueCodecDenial::Malformed);
    };
    if version != 1 {
        return Err(ValueCodecDenial::UnsupportedVersion {
            expected: 1,
            observed: u32::from(version),
        });
    }
    if bytes.len() != expected {
        return Err(ValueCodecDenial::Malformed);
    }
    let mut min = [CanonicalF64(0); D];
    let mut max = min;
    let (endpoints, _) = payload.as_chunks::<8>();
    for (slot, bytes) in min.iter_mut().chain(&mut max).zip(endpoints) {
        let bits = u64::from_le_bytes(*bytes);
        *slot = FiniteCanonicalF64::from_wire_bits(bits)
            .ok_or(ValueCodecDenial::NonCanonical)?
            .into();
    }
    Ok((min, max))
}

#[cfg(test)]
mod tests {
    use super::*;
    use worth_foundational::facade::{
        decode_binary_value, encode_binary_value, BinaryValueDelegate,
    };

    struct Box2;
    impl BinaryValueDelegate for Box2 {
        type Value = AxisBounds<CanonicalF64, 2>;
        const MAXIMUM_WIRE_BYTES: usize = 33;

        fn encode(
            value: &Self::Value,
            writer: &mut dyn BinaryValueWriter,
        ) -> Result<(), ValueCodecDenial> {
            encode_f64_box(*value, writer)
        }

        fn admit(
            bytes: &[u8],
            admission: &mut ValueDecodeAdmission<'_>,
        ) -> Result<Self::Value, ValueCodecDenial> {
            decode_f64_box(bytes, admission)
        }
    }

    #[test]
    fn finite_box_probe_uses_canonical_little_endian_bits() {
        let (negative, zero, positive) = (-2.0_f64, 0.0_f64, 4.0_f64);
        let coords = ([negative, -zero], [positive, positive]);
        let probe = (
            coords.0.map(CanonicalF64::from_f64),
            coords.1.map(CanonicalF64::from_f64),
        );
        let mut expected = [0; 33];
        expected[0] = 1;
        expected[1..9].copy_from_slice(&negative.to_le_bytes());
        expected[17..25].copy_from_slice(&positive.to_le_bytes());
        expected[25..33].copy_from_slice(&positive.to_le_bytes());
        let encoded = encode_binary_value::<Box2>(&probe).unwrap();
        assert_eq!(encoded.as_bytes(), expected);
        let (_, upper) = decode_binary_value::<Box2>(&expected).unwrap();
        assert_eq!(upper.map(CanonicalF64::as_f64), [positive; 2]);
        for bad in [-0.0, f64::INFINITY, f64::NEG_INFINITY, f64::NAN] {
            expected[9..17].copy_from_slice(&bad.to_le_bytes());
            assert_eq!(
                decode_binary_value::<Box2>(&expected),
                Err(ValueCodecDenial::NonCanonical)
            );
        }
    }
}
