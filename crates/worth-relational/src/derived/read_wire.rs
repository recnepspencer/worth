//! Ordered dependency records for the journal and checkpoint. Repeated
//! observations name a literal in this commit or checkpoint record. Every read
//! still occupies its original position, including misses and repeats.
use super::recorded::{Read, Scan};
use crate::rows::RowKey;
use std::collections::BTreeMap;
use std::sync::Arc;
use worth_id::{u32_to_usize, SchemaAspectId, Stamp};
use worth_value::{encode_column, ColumnReader, ColumnWriter, Error as ValueError};

fn sibling(prior: &Read, aspect: SchemaAspectId) -> Option<RowKey> {
    let Read::Row { key, .. } = prior else {
        return None;
    };
    Some(RowKey::new(key.scope(), key.cluster(), key.entity(), aspect).with_item(key.item()))
}

const REPEAT: u8 = 5;

// The order is solely for looking up exact identities. Ordinals come from
// the first appearance in wire order, never from map iteration.
#[derive(Eq, PartialEq, Ord, PartialOrd)]
enum Identity {
    Row(RowKey, Option<Stamp>),
    Range(Box<(RowKey, RowKey, Option<RowKey>)>, u64, Option<Stamp>),
    Output(super::state::Target, RowKey, Stamp, bool),
    Region(Vec<u8>),
}

#[derive(Default)]
pub(super) struct Literals(BTreeMap<Identity, u32>);

impl Literals {
    fn previous(&mut self, read: &Read) -> Result<Option<u32>, ValueError> {
        let key = match read {
            Read::Row { key, seen } => Identity::Row(*key, *seen),
            Read::Range(scan) => Identity::Range(
                Box::new((scan.keys.low, scan.keys.high, scan.keys.part)),
                scan.count,
                scan.newest,
            ),
            Read::Output {
                target,
                row,
                seen,
                observed,
            } => Identity::Output(*target, *row, *seen, *observed),
            // The canonical column includes the entire predicate, partition,
            // rank limit, predecessor and projected aspects.
            Read::Region { region } => Identity::Region(encode_column(&**region)?.into_vec()),
        };
        let next = u32::try_from(self.0.len()).map_err(|_| ValueError::OutOfRange {
            what: "derived literal count",
        })?;
        let first = *self.0.entry(key).or_insert(next);
        Ok((first != next).then_some(first))
    }
}

pub(super) fn put_reads(
    out: &mut ColumnWriter,
    reads: &[Read],
    literals: &mut Literals,
) -> Result<(), ValueError> {
    let count = u32::try_from(reads.len()).map_err(|_| ValueError::OutOfRange {
        what: "derived read count",
    })?;
    out.write(&count)?;
    let mut prior = None;
    for read in reads {
        if let Some(first) = literals.previous(read)? {
            out.write_tag_u8(REPEAT);
            out.write(&first)?;
        } else if let Read::Row { key, seen } = read
            && prior.and_then(|r| sibling(r, key.aspect())) == Some(*key)
        {
            out.write_tag_u8(4);
            out.write(&key.aspect().get())?;
            out.write(seen)?;
        } else {
            put_read(out, read)?;
        }
        prior = Some(read);
    }
    Ok(())
}

#[derive(Default)]
pub(super) struct Decoded {
    literals: Literals,
    values: Vec<Read>,
}

pub(super) fn get_reads(
    input: &mut ColumnReader<'_>,
    decoded: &mut Decoded,
) -> Result<Vec<Read>, ValueError> {
    let count: u32 = input.read()?;
    let mut reads = Vec::with_capacity(u32_to_usize(count).min(64));
    for _ in 0..count {
        let tag = input.read_tag_u8()?;
        let invalid = ValueError::NonCanonical {
            reason: "derived read reference",
        };
        if tag == REPEAT {
            let first: u32 = input.read()?;
            // Only prior literals have slots. A reference cannot form a chain.
            reads.push(
                decoded
                    .values
                    .get(u32_to_usize(first))
                    .ok_or(invalid)?
                    .clone(),
            );
        } else {
            let read = get_read(input, tag, reads.last())?;
            if decoded.literals.previous(&read)?.is_some() {
                return Err(invalid);
            }
            decoded.values.push(read.clone());
            reads.push(read);
        }
    }
    reads.shrink_to_fit();
    Ok(reads)
}

fn put_read(out: &mut ColumnWriter, read: &Read) -> Result<(), ValueError> {
    match read {
        Read::Row { key, seen } => {
            out.write_tag_u8(0);
            out.write(key)?;
            out.write(seen)
        }
        Read::Range(scan) => {
            out.write_tag_u8(1);
            out.write(&scan.keys.low)?;
            out.write(&scan.keys.high)?;
            out.write(&scan.keys.part)?;
            out.write(&(scan.count, scan.newest))
        }
        Read::Output {
            target,
            row,
            seen,
            observed,
        } => {
            out.write_tag_u8(2);
            out.write(target)?;
            out.write(row)?;
            out.write(&(*seen, *observed))
        }
        Read::Region { region } => {
            out.write_tag_u8(3);
            out.write(&**region)
        }
    }
}

fn get_read(
    input: &mut ColumnReader<'_>,
    tag: u8,
    prior: Option<&Read>,
) -> Result<Read, ValueError> {
    Ok(match tag {
        0 | 4 => {
            let invalid = ValueError::NonCanonical {
                reason: "derived point read prefix",
            };
            let key = if tag == 4 {
                let aspect = SchemaAspectId::new(input.read()?);
                prior.and_then(|r| sibling(r, aspect)).ok_or(invalid)?
            } else {
                let key: RowKey = input.read()?;
                if prior.and_then(|r| sibling(r, key.aspect())) == Some(key) {
                    return Err(invalid);
                }
                key
            };
            Read::Row {
                key,
                seen: input.read()?,
            }
        }
        1 => {
            let (low, high, part) = (input.read()?, input.read()?, input.read()?);
            let (count, newest) = input.read()?;
            Read::Range(Scan {
                keys: Arc::new(worth_signal::RangeKeys { low, high, part }),
                count,
                newest,
            })
        }
        2 => {
            let (target, row) = (input.read()?, input.read()?);
            let (seen, observed) = input.read()?;
            Read::Output {
                target,
                row,
                seen,
                observed,
            }
        }
        3 => Read::Region {
            region: Arc::new(input.read()?),
        },
        _ => {
            return Err(ValueError::OutOfRange {
                what: "derived read tag",
            })
        }
    })
}
