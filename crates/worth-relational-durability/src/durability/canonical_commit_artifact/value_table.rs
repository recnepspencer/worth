//! One commit-local table of MessagePack scalar values and aligned byte
//! suffixes, declared at their first occurrence in wire traversal order.

use std::collections::HashMap;
use worth_execution::ExecutionMemoryReservation;
use worth_relational_contracts::internal_port::durability::canonical_commit_artifact::borrowed_payload::cursor::Cursor;

mod bulk;
mod decode;
mod encode;
pub(super) use decode::decode;
pub(super) use encode::Normalization;

const REFERENCE: u8 = 0xc1;
const MAX_REFERENCE_BYTES: usize = 6;
const WORK_BYTES: usize = 4096;

pub(super) enum Work {
    Scan(usize),
    Reserve(u64),
}

pub(super) enum Failure<E> {
    Malformed,
    Allocation,
    Request(E),
}

// Index order is the traversal order. The map is used only for equality and
// never supplies an ordering, a wire value, or an identity.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Literal<'a> {
    bytes: &'a [u8],
    bulk: bool,
}

struct Values<'a> {
    indexes: HashMap<Literal<'a>, u32>,
    literals: Vec<Literal<'a>>,
    funded: usize,
    memory: Vec<ExecutionMemoryReservation>,
}

impl<'a> Values<'a> {
    fn new() -> Self {
        Self {
            indexes: HashMap::new(),
            literals: Vec::new(),
            funded: 0,
            memory: Vec::new(),
        }
    }

    fn declare<E>(
        &mut self,
        literal: Literal<'a>,
        work: &mut impl FnMut(Work) -> Result<Option<ExecutionMemoryReservation>, E>,
    ) -> Result<(), Failure<E>> {
        let index = u32::try_from(self.literals.len()).map_err(|_| Failure::Malformed)?;
        if self.literals.len() == self.funded {
            let added = self.funded.max(8);
            // Allow for both tables, their spare capacity and the transient
            // old allocation during growth. Keep the grants through drop.
            let bytes = added.checked_mul(160).ok_or(Failure::Allocation)?;
            if let Some(memory) = work(Work::Reserve(bytes as u64)).map_err(Failure::Request)? {
                self.memory.push(memory);
            }
            self.indexes
                .try_reserve(added)
                .map_err(|_| Failure::Allocation)?;
            self.literals
                .try_reserve_exact(added)
                .map_err(|_| Failure::Allocation)?;
            self.funded += added;
        }
        self.indexes.insert(literal, index);
        self.literals.push(literal);
        Ok(())
    }

    fn resolve(&self, reference: &[u8]) -> Option<Literal<'a>> {
        let index = reference[1..]
            .iter()
            .enumerate()
            .fold(0_u32, |value, (group, byte)| {
                value | (u32::from(byte & 0x7f) << (group * 7))
            });
        self.literals.get(index as usize).copied()
    }
}

enum Token<'a> {
    Literal {
        original: &'a [u8],
        prefix: usize,
        children: usize,
    },
    Reference {
        original: &'a [u8],
        index: &'a [u8],
        prefix: &'a [u8],
        layout: Option<bulk::Layout>,
    },
}

fn eligible(original: &[u8], children: usize, prefix: usize) -> Option<Literal<'_>> {
    (children == 0 && original.len() > MAX_REFERENCE_BYTES).then(|| Literal {
        bytes: &original[prefix..],
        bulk: prefix != 0,
    })
}

fn token<'a, E>(
    cursor: &mut Cursor<'a, '_>,
    input: &'a [u8],
    references: bool,
) -> Result<Token<'a>, Failure<E>> {
    if references && input.starts_with(&bulk::ESCAPE) {
        cursor
            .take(bulk::ESCAPE.len())
            .map_err(|_| Failure::Malformed)?;
        let layout = bulk::layout(&input[bulk::ESCAPE.len()..]).ok_or(Failure::Malformed)?;
        let prefix = cursor.take(layout.prefix).map_err(|_| Failure::Malformed)?;
        let (index, _) = cursor.token(true).map_err(|_| Failure::Malformed)?;
        if index[0] != REFERENCE {
            return Err(Failure::Malformed);
        }
        let width = bulk::ESCAPE.len() + prefix.len() + index.len();
        return Ok(Token::Reference {
            original: &input[..width],
            index,
            prefix,
            layout: Some(layout),
        });
    }
    if let Some(layout) = bulk::layout(input)
        && let Some(original) = layout.literal(input)
    {
        cursor
            .take(original.len())
            .map_err(|_| Failure::Malformed)?;
        return Ok(Token::Literal {
            original,
            prefix: layout.prefix,
            children: 0,
        });
    }
    let (original, children) = cursor.token(references).map_err(|_| Failure::Malformed)?;
    if original[0] == REFERENCE {
        return Ok(Token::Reference {
            original,
            index: original,
            prefix: &[],
            layout: None,
        });
    }
    Ok(Token::Literal {
        original,
        prefix: 0,
        children,
    })
}

/// Walk the exact MessagePack tree. Packed arrays contain their own whole
/// child sequence; every normalized reference occupies a single value slot.
fn scan<'a, E>(
    input: &'a [u8],
    references: bool,
    visit: impl FnMut(usize, Token<'a>, usize) -> Result<(), Failure<E>>,
) -> Result<usize, Failure<E>> {
    scan_parts(&[input], references, visit)
}

/// The producer can lend the framing and already encoded fields as slices.
/// Each slice must end on a whole token. Tree state and byte offsets carry
/// across all slices, so the value table observes the original wire order.
fn scan_parts<'a, E>(
    parts: &[&'a [u8]],
    references: bool,
    mut visit: impl FnMut(usize, Token<'a>, usize) -> Result<(), Failure<E>>,
) -> Result<usize, Failure<E>> {
    let mut pending = 1_usize;
    let mut offset = 0_usize;
    let mut uncharged = 0_usize;
    for &part in parts {
        let mut cursor = Cursor::for_frame(part);
        let mut local = 0;
        while local < part.len() {
            let token = token(&mut cursor, &part[local..], references)?;
            let (length, children) = match token {
                Token::Literal {
                    original, children, ..
                } => (original.len(), children),
                Token::Reference { original, .. } => (original.len(), 0),
            };
            pending = pending
                .checked_sub(1)
                .and_then(|rest| rest.checked_add(children))
                .ok_or(Failure::Malformed)?;
            let end = offset.checked_add(length).ok_or(Failure::Malformed)?;
            uncharged += length;
            let charge = if uncharged >= WORK_BYTES {
                std::mem::take(&mut uncharged)
            } else {
                0
            };
            visit(offset, token, charge)?;
            offset = end;
            local += length;
        }
        cursor.finish().map_err(|_| Failure::Malformed)?;
    }
    if pending != 0 {
        return Err(Failure::Malformed);
    }
    Ok(uncharged)
}

#[cfg(test)]
mod tests;
