use super::{
    bulk, eligible, scan_parts, Failure, Token, Values, Work, MAX_REFERENCE_BYTES, REFERENCE,
};
use worth_execution::ExecutionMemoryReservation;

struct Substitution {
    offset: usize,
    original_bytes: usize,
    prefix: usize,
    index: u32,
}

pub(in super::super) struct Normalization {
    substitutions: Vec<Substitution>,
    body_len: usize,
    memory: Vec<ExecutionMemoryReservation>,
}

impl Normalization {
    /// Time is linear in input bytes under ordinary hash lookup. Scratch grows
    /// with distinct scalar values and reference occurrences.
    pub(in super::super) fn build<E>(
        logical: &[&[u8]],
        mut work: impl FnMut(Work) -> Result<Option<ExecutionMemoryReservation>, E>,
    ) -> Result<Self, Failure<E>> {
        let logical_len = logical
            .iter()
            .try_fold(0_usize, |len, part| len.checked_add(part.len()))
            .ok_or(Failure::Malformed)?;
        let mut table = Values::new();
        let mut plan = Self {
            substitutions: Vec::new(),
            body_len: logical_len,
            memory: Vec::new(),
        };
        let residual = scan_parts(logical, false, |offset, token, charge| {
            if charge != 0 {
                work(Work::Scan(charge)).map_err(Failure::Request)?;
            }
            let Token::Literal {
                original,
                prefix,
                children,
            } = token
            else {
                return Err(Failure::Malformed);
            };
            if let Some(literal) = eligible(original, children, prefix) {
                if let Some(index) = table.indexes.get(&literal).copied() {
                    plan.substitute(offset, original.len(), prefix, index, &mut work)?;
                } else {
                    table.declare(literal, &mut work)?;
                }
            }
            Ok(())
        })?;
        work(Work::Scan(residual)).map_err(Failure::Request)?;
        Ok(plan)
    }

    fn substitute<E>(
        &mut self,
        offset: usize,
        original_bytes: usize,
        prefix: usize,
        index: u32,
        work: &mut impl FnMut(Work) -> Result<Option<ExecutionMemoryReservation>, E>,
    ) -> Result<(), Failure<E>> {
        if self.substitutions.len() == self.substitutions.capacity() {
            let additional = self.substitutions.capacity().max(8);
            let bytes = additional
                .checked_mul(2 * size_of::<Substitution>())
                .ok_or(Failure::Allocation)?;
            if let Some(memory) = work(Work::Reserve(bytes as u64)).map_err(Failure::Request)? {
                self.memory.push(memory);
            }
            self.substitutions
                .try_reserve_exact(additional)
                .map_err(|_| Failure::Allocation)?;
        }
        let wrapper = if prefix == 0 {
            0
        } else {
            bulk::ESCAPE.len() + prefix
        };
        self.body_len -= original_bytes - (wrapper + reference_len(index));
        self.substitutions.push(Substitution {
            offset,
            original_bytes,
            prefix,
            index,
        });
        Ok(())
    }

    pub(in super::super) fn body_len(&self) -> usize {
        self.body_len
    }

    pub(in super::super) fn emit<E>(
        &self,
        logical: &[&[u8]],
        mut sink: impl FnMut(&[u8]) -> Result<(), E>,
    ) -> Result<(), E> {
        let mut substitutions = self.substitutions.iter().peekable();
        let mut offset = 0;
        for part in logical {
            let end = offset + part.len();
            let mut start = 0;
            while let Some(substitution) = substitutions.next_if(|entry| entry.offset < end) {
                let token = substitution.offset - offset;
                sink(&part[start..token])?;
                if substitution.prefix != 0 {
                    sink(&bulk::ESCAPE)?;
                    sink(&part[token..token + substitution.prefix])?;
                }
                let mut reference = [REFERENCE; MAX_REFERENCE_BYTES];
                let len = reference_len(substitution.index);
                let mut index = substitution.index;
                for byte in &mut reference[1..len - 1] {
                    *byte = (index as u8 & 0x7f) | 0x80;
                    index >>= 7;
                }
                reference[len - 1] = index as u8;
                sink(&reference[..len])?;
                start = token + substitution.original_bytes;
            }
            sink(&part[start..])?;
            offset = end;
        }
        Ok(())
    }
}

fn reference_len(index: u32) -> usize {
    1 + ((u32::BITS - index.leading_zeros()).max(1) as usize).div_ceil(7)
}
