//! A commit-local table of complete MessagePack scalar values, including map
//! keys. The first occurrence declares the value at its traversal index. Every
//! subsequent occurrence is a reference to that index. Container headers and
//! scalars too short to save space stay in the token stream.

use std::collections::HashMap;
use worth_execution::ExecutionMemoryReservation;
use worth_relational_contracts::internal_port::durability::canonical_commit_artifact::borrowed_payload::cursor::Cursor;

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
struct Values<'a> {
    indexes: HashMap<&'a [u8], u32>,
    literals: Vec<&'a [u8]>,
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
        literal: &'a [u8],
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

    fn resolve(&self, reference: &[u8]) -> Option<&'a [u8]> {
        let index = reference[1..]
            .iter()
            .enumerate()
            .fold(0_u32, |value, (group, byte)| {
                value | (u32::from(byte & 0x7f) << (group * 7))
            });
        self.literals.get(index as usize).copied()
    }
}

fn eligible(token: &[u8], children: usize) -> bool {
    children == 0 && token.len() > MAX_REFERENCE_BYTES
}

/// Walk one tree in wire order. References represent a single scalar token,
/// so they have the same child count as the first literal that declared them.
fn scan<'a, E>(
    input: &'a [u8],
    references: bool,
    mut visit: impl FnMut(usize, &'a [u8], usize, usize) -> Result<(), Failure<E>>,
) -> Result<usize, Failure<E>> {
    let mut cursor = Cursor::for_frame(input);
    let mut pending = 1_usize;
    let mut offset = 0;
    let mut charged = 0;
    while pending != 0 {
        let (token, children) = cursor.token(references).map_err(|_| Failure::Malformed)?;
        pending = (pending - 1)
            .checked_add(children)
            .ok_or(Failure::Malformed)?;
        let uncharged = offset + token.len() - charged;
        let charge = if uncharged >= WORK_BYTES {
            charged += uncharged;
            uncharged
        } else {
            0
        };
        visit(offset, token, children, charge)?;
        offset += token.len();
    }
    cursor.finish().map_err(|_| Failure::Malformed)?;
    Ok(offset - charged)
}

#[cfg(test)]
mod tests;
