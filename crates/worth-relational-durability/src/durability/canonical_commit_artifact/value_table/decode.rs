use super::{eligible, scan, Failure, Token, Values, Work};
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
    let residual = scan(body, true, |offset, token, charge| {
        if charge != 0 {
            work(Work::Scan(charge)).map_err(Failure::Request)?;
        }
        match token {
            Token::Reference {
                original,
                index,
                prefix,
                layout,
            } => {
                let literal = table.resolve(index).ok_or(Failure::Malformed)?;
                if literal.bulk != layout.is_some()
                    || layout.is_some_and(|layout| !layout.admits_reference(prefix, literal.bytes))
                {
                    return Err(Failure::Malformed);
                }
                emit(&body[start..offset], logical_len, &mut emitted, &mut sink)?;
                emit(prefix, logical_len, &mut emitted, &mut sink)?;
                emit(literal.bytes, logical_len, &mut emitted, &mut sink)?;
                start = offset + original.len();
            }
            Token::Literal {
                original,
                prefix,
                children,
            } => {
                if let Some(literal) = eligible(original, children, prefix) {
                    if table.indexes.contains_key(&literal) {
                        return Err(Failure::Malformed);
                    }
                    table.declare(literal, &mut work)?;
                }
            }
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
