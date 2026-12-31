use crate::{Error, WorthSummary};
use worth_value::encode_column;
use worth_value::MAX_SUMMARY_BYTES;

/// Check a summary at declaration admission. Finite witnesses can refute
/// an unlawful implementation but cannot prove the law for all inputs.
pub(crate) fn validate_summary<S: WorthSummary>() -> Result<(), Error> {
    let refuse = |law| Error::UnlawfulSummary {
        reduction: std::any::type_name::<S>(),
        law,
    };
    if !(S::MIN_WIRE_BYTES..=MAX_SUMMARY_BYTES).contains(&S::MAX_WIRE_BYTES) {
        return Err(refuse("wire bound"));
    }
    let samples = S::samples();
    if !(3..=16).contains(&samples.len()) {
        return Err(refuse("sample count"));
    }
    let empty = S::empty();
    let check_wire = |value: &S| {
        let bytes = encode_column(value).map_err(|_| refuse("encoding"))?;
        // The outer fingerprint is not part of the summary payload.
        if bytes.as_bytes().len() > S::MAX_WIRE_BYTES + size_of::<u64>() {
            return Err(refuse("wire bound"));
        }
        Ok(())
    };
    check_wire(&empty)?;
    if empty.combine(&empty) != empty {
        return Err(refuse("identity"));
    }
    for a in &samples {
        check_wire(a)?;
        if empty.combine(a) != *a {
            return Err(refuse("left identity"));
        }
        if a.combine(&empty) != *a {
            return Err(refuse("right identity"));
        }
        for b in &samples {
            let ab = a.combine(b);
            check_wire(&ab)?;
            for c in &samples {
                let left = ab.combine(c);
                if left != a.combine(&b.combine(c)) {
                    return Err(refuse("associativity"));
                }
                check_wire(&left)?;
            }
        }
    }
    Ok(())
}
