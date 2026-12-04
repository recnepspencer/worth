use super::{eligible, scan, Failure, Values, Work, REFERENCE};
use worth_execution::ExecutionMemoryReservation;

/// Decode the one table grammar. Check declaration uniqueness and reference
/// bounds directly against the recorded input, without planning an encoding.
pub(in super::super) fn decode<E>(
    body: &[u8],
    logical_len: usize,
    mut work: impl FnMut(Work) -> Result<Option<ExecutionMemoryReservation>, E>,
    mut sink: impl FnMut(&[u8]) -> Result<(), E>,
) -> Result<(), Failure<E>> {
    let mut table = Values::new();
    let mut emitted = 0_usize;
    let mut start = 0;
    let residual = scan(body, true, |offset, token, children, charge| {
        if charge != 0 {
            work(Work::Scan(charge)).map_err(Failure::Request)?;
        }
        if token[0] == REFERENCE {
            let literal = table.resolve(token).ok_or(Failure::Malformed)?;
            emit(&body[start..offset], logical_len, &mut emitted, &mut sink)?;
            emit(literal, logical_len, &mut emitted, &mut sink)?;
            start = offset + token.len();
        } else if eligible(token, children) {
            if table.indexes.contains_key(token) {
                return Err(Failure::Malformed);
            }
            table.declare(token, &mut work)?;
        }
        Ok(())
    })?;
    work(Work::Scan(residual)).map_err(Failure::Request)?;
    emit(&body[start..], logical_len, &mut emitted, &mut sink)?;
    if emitted != logical_len {
        return Err(Failure::Malformed);
    }
    Ok(())
}

fn emit<E>(
    bytes: &[u8],
    logical_len: usize,
    emitted: &mut usize,
    sink: &mut impl FnMut(&[u8]) -> Result<(), E>,
) -> Result<(), Failure<E>> {
    *emitted = emitted
        .checked_add(bytes.len())
        .filter(|n| *n <= logical_len)
        .ok_or(Failure::Malformed)?;
    sink(bytes).map_err(Failure::Request)
}
