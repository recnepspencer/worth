//! Long-range deduplication of one logical canonical frame payload.
//!
//! A single commit repeats each large authored value across its patch, merged
//! plan, authored index writes and descriptive touches. The coding stores every
//! repeated run of at least `MIN_COPY` bytes once and replaces later runs with
//! a back-reference, so each unique value reaches the medium at most once.
//! The logical bytes, their digest and every decoded owner stay unchanged.
//!
//! Operations grammar (LEB128 `u64`, minimal): repeated
//! `literal_len, literal bytes, copy_len[, distance]`, where only the final
//! operation has `copy_len == 0`. A copy reads `copy_len` already produced
//! bytes starting `distance` bytes back, never overlapping its own output.
//! Encoding is deterministic; readmission re-plans the expanded bytes and
//! refuses any stored coding that differs from that single canonical plan.

/// Anchor spacing and hash width. Any repeat of `2 * WINDOW - 1` bytes is found.
const WINDOW: usize = 128;
/// The shortest stored back-reference; shorter repeats stay literal.
pub(crate) const MIN_COPY: usize = WINDOW;
const HASH_BASE: u64 = 0x0100_0000_01b3;
const WORK_CHUNK: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Operation {
    literal: usize,
    copy: usize,
    distance: usize,
}

/// The canonical coding of one logical payload, when it is strictly smaller.
pub(crate) struct DedupPlan {
    operations: Vec<Operation>,
    operations_len: usize,
}

/// Bytes of scratch a plan over `logical_len` bytes may hold at once.
pub(crate) fn plan_scratch_bytes(logical_len: usize) -> Option<u64> {
    let table = table_len(logical_len).checked_mul(size_of::<u64>())?;
    let operations = operation_bound(logical_len).checked_mul(size_of::<Operation>())?;
    u64::try_from(table.checked_add(operations)?).ok()
}

fn table_len(logical_len: usize) -> usize {
    (logical_len / WINDOW).max(32).next_power_of_two() * 2
}

fn operation_bound(logical_len: usize) -> usize {
    logical_len / MIN_COPY + 1
}

fn window_hash(window: &[u8]) -> u64 {
    window.iter().fold(0_u64, |hash, byte| {
        hash.wrapping_mul(HASH_BASE).wrapping_add(u64::from(*byte))
    })
}

fn slot(hash: u64, bits: u32) -> usize {
    (hash.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> (64 - bits)) as usize
}

/// An anchor's table entry: its hash's high half tags its one-based start.
/// Equal windows have equal hashes, so a probe whose tag differs cannot
/// repeat the anchor and is refused before any byte comparison.
fn entry(hash: u64, start: usize) -> u64 {
    (hash & !u64::from(u32::MAX)) | (start as u64 + 1)
}

impl DedupPlan {
    /// Plan the coding of `logical`, or `None` when it would not shrink the
    /// payload. `charge` is called once per 4 KiB of scanned input.
    pub(crate) fn build<E>(
        logical: &[u8],
        mut charge: impl FnMut(u64) -> Result<(), E>,
    ) -> Result<Option<Self>, E> {
        let n = logical.len();
        if n < 2 * WINDOW || u32::try_from(n).is_err() {
            return Ok(None);
        }
        let table_len = table_len(n);
        let bits = table_len.trailing_zeros();
        let mut table = vec![0_u64; table_len];
        let mut operations = Vec::with_capacity(operation_bound(n));
        let high = (1..WINDOW).fold(1_u64, |power, _| power.wrapping_mul(HASH_BASE));
        let (mut at, mut literal_start, mut next_anchor) = (0, 0, 0);
        let mut hash = window_hash(&logical[..WINDOW]);
        let mut charged = 0;
        // The rolling hash at the last anchor start the scan passed through:
        // equal to that anchor's `window_hash`, so it is not recomputed.
        let mut passed: Option<(usize, u64)> = None;
        while at + WINDOW <= n {
            if at - charged >= WORK_CHUNK {
                charge((at - charged) as u64)?;
                charged = at;
            }
            while next_anchor + WINDOW <= at {
                let anchor = match passed {
                    Some((start, hash)) if start == next_anchor => hash,
                    _ => window_hash(&logical[next_anchor..next_anchor + WINDOW]),
                };
                table[slot(anchor, bits)] = entry(anchor, next_anchor);
                next_anchor += WINDOW;
            }
            if at % WINDOW == 0 {
                passed = Some((at, hash));
            }
            if let Some((start, copy, distance)) =
                Self::copy_at(logical, &table, hash, bits, at, literal_start)
            {
                operations.push(Operation {
                    literal: start - literal_start,
                    copy,
                    distance,
                });
                at = start + copy;
                literal_start = at;
                if at + WINDOW <= n {
                    hash = window_hash(&logical[at..at + WINDOW]);
                }
                continue;
            }
            if at + WINDOW < n {
                hash = hash
                    .wrapping_sub(u64::from(logical[at]).wrapping_mul(high))
                    .wrapping_mul(HASH_BASE)
                    .wrapping_add(u64::from(logical[at + WINDOW]));
            }
            at += 1;
        }
        charge((n - charged) as u64)?;
        operations.push(Operation {
            literal: n - literal_start,
            copy: 0,
            distance: 0,
        });
        let operations_len = operations.iter().map(Operation::encoded_len).sum();
        let coded = contracts_prefix_len() + operations_len;
        Ok((coded < n).then_some(Self {
            operations,
            operations_len,
        }))
    }

    /// The verified copy beginning at or before `at`: its destination start,
    /// length and distance. Sources end at or before `at`, so a copy never
    /// overlaps its own output.
    fn copy_at(
        logical: &[u8],
        table: &[u64],
        hash: u64,
        bits: u32,
        at: usize,
        literal_start: usize,
    ) -> Option<(usize, usize, usize)> {
        let entry = table[slot(hash, bits)];
        if (entry ^ hash) >> 32 != 0 {
            return None;
        }
        let source = (entry as u32 as usize).checked_sub(1)?;
        if source + WINDOW > at || logical[source..source + WINDOW] != logical[at..at + WINDOW] {
            return None;
        }
        let distance = at - source;
        let mut forward = WINDOW;
        while at + forward < logical.len()
            && source + forward < at
            && logical[source + forward] == logical[at + forward]
        {
            forward += 1;
        }
        let mut back = 0;
        while back < at - literal_start
            && back < source
            && forward + back < distance
            && logical[source - back - 1] == logical[at - back - 1]
        {
            back += 1;
        }
        (forward + back >= MIN_COPY).then_some((at - back, forward + back, distance))
    }

    /// Complete coded payload length: tag, seal and operations.
    pub(crate) fn payload_len(&self) -> usize {
        contracts_prefix_len() + self.operations_len
    }

    /// Emit the operations stream for `logical` in bounded slices.
    pub(crate) fn emit_operations<E>(
        &self,
        logical: &[u8],
        mut sink: impl FnMut(&[u8]) -> Result<(), E>,
    ) -> Result<(), E> {
        let mut cursor = 0;
        let mut varint = [0_u8; 10];
        for operation in &self.operations {
            sink(leb128(operation.literal, &mut varint))?;
            for chunk in logical[cursor..cursor + operation.literal].chunks(WORK_CHUNK) {
                sink(chunk)?;
            }
            cursor += operation.literal;
            sink(leb128(operation.copy, &mut varint))?;
            if operation.copy != 0 {
                sink(leb128(operation.distance, &mut varint))?;
                cursor += operation.copy;
            }
        }
        Ok(())
    }

    /// True when `stored` is exactly this plan's operations for `logical`,
    /// charging/polling `charge` every `WORK_CHUNK` emitted bytes.
    pub(crate) fn matches_operations_with_charge<E>(
        &self,
        logical: &[u8],
        stored: &[u8],
        mut charge: impl FnMut(u64) -> Result<(), E>,
    ) -> Result<bool, E> {
        enum Stop<E> {
            Mismatch,
            Charge(E),
        }
        let mut remaining = stored;
        let mut pending = 0_u64;
        let compared = self.emit_operations(logical, |bytes| {
            pending += bytes.len() as u64;
            if pending >= WORK_CHUNK as u64 {
                charge(pending).map_err(Stop::Charge)?;
                pending = 0;
            }
            remaining = remaining.strip_prefix(bytes).ok_or(Stop::Mismatch)?;
            Ok(())
        });
        match compared {
            Ok(()) => {
                if pending != 0 {
                    charge(pending)?;
                }
                Ok(remaining.is_empty())
            }
            Err(Stop::Mismatch) => Ok(false),
            Err(Stop::Charge(cause)) => Err(cause),
        }
    }

    /// True when `stored` is exactly this plan's operations for `logical`.
    #[cfg(test)]
    pub(crate) fn matches_operations(&self, logical: &[u8], stored: &[u8]) -> bool {
        self.matches_operations_with_charge(logical, stored, |_| {
            Ok::<(), std::convert::Infallible>(())
        })
        .unwrap_or_else(|never| match never {})
    }
}

impl Operation {
    fn encoded_len(&self) -> usize {
        let varint = |value: usize| (usize::BITS - value.max(1).leading_zeros()).div_ceil(7);
        let mut len = varint(self.literal) as usize + self.literal + varint(self.copy) as usize;
        if self.copy != 0 {
            len += varint(self.distance) as usize;
        }
        len
    }
}

fn contracts_prefix_len() -> usize {
    worth_relational_contracts::internal_port::durability::canonical_commit_artifact::coded_payload::CODED_PREFIX_LEN
}

fn leb128(mut value: usize, buffer: &mut [u8; 10]) -> &[u8] {
    let mut len = 0;
    loop {
        let byte = (value & 0x7f) as u8;
        value >>= 7;
        buffer[len] = byte | if value == 0 { 0 } else { 0x80 };
        len += 1;
        if value == 0 {
            return &buffer[..len];
        }
    }
}

/// One decoded operation borrowed from the stored stream.
pub(crate) enum StoredOperation<'a> {
    Literal(&'a [u8]),
    Copy { len: usize, distance: usize },
}

/// Walk `operations`, validating grammar and bounds against the produced
/// length, and visit each part. Returns the complete logical length.
pub(crate) fn walk_operations<E>(
    operations: &[u8],
    maximum: usize,
    malformed: impl Fn() -> E,
    mut visit: impl FnMut(StoredOperation<'_>) -> Result<(), E>,
) -> Result<usize, E> {
    let mut rest = operations;
    let mut produced = 0_usize;
    loop {
        let literal = read_leb128(&mut rest).ok_or_else(&malformed)?;
        let bytes = rest.get(..literal).ok_or_else(&malformed)?;
        rest = &rest[literal..];
        produced = produced
            .checked_add(literal)
            .filter(|total| *total <= maximum)
            .ok_or_else(&malformed)?;
        if literal != 0 {
            visit(StoredOperation::Literal(bytes))?;
        }
        let copy = read_leb128(&mut rest).ok_or_else(&malformed)?;
        if copy == 0 {
            return if rest.is_empty() {
                Ok(produced)
            } else {
                Err(malformed())
            };
        }
        let distance = read_leb128(&mut rest).ok_or_else(&malformed)?;
        if copy < MIN_COPY || distance < copy || distance > produced {
            return Err(malformed());
        }
        produced = produced
            .checked_add(copy)
            .filter(|total| *total <= maximum)
            .ok_or_else(&malformed)?;
        visit(StoredOperation::Copy {
            len: copy,
            distance,
        })?;
    }
}

fn read_leb128(input: &mut &[u8]) -> Option<usize> {
    let mut value = 0_u64;
    for (index, byte) in input.iter().enumerate().take(10) {
        let bits = u64::from(byte & 0x7f);
        if index == 9 && bits > 1 {
            return None;
        }
        value |= bits << (7 * index);
        if byte & 0x80 == 0 {
            // Minimal form: no trailing zero group after the first byte.
            if index > 0 && *byte == 0 {
                return None;
            }
            *input = &input[index + 1..];
            return usize::try_from(value).ok();
        }
    }
    None
}

#[cfg(test)]
#[path = "payload_dedup/tests.rs"]
pub mod tests;
