//! Ordered dependency records for the journal and checkpoint. A producer
//! often reads several fields of one physical row in succession. Carry the
//! common key once, only right after another row read, while retaining every logical aspect and observation.
use super::persist::Read;
use crate::rows::RowKey;
use std::sync::Arc;
use worth_id::SchemaAspectId;
use worth_value::{ColumnReader, ColumnWriter, Error as ValueError};

fn sibling(prior: &Read, aspect: SchemaAspectId) -> Option<RowKey> {
    let Read::Row { key, .. } = prior else {
        return None;
    };
    Some(RowKey::new(key.scope(), key.cluster(), key.entity(), aspect).with_item(key.item()))
}

pub(super) fn put_reads(out: &mut ColumnWriter, reads: &[Read]) -> Result<(), ValueError> {
    let mut prior = None;
    for read in reads {
        if let Read::Row { key, seen } = read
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

fn put_read(out: &mut ColumnWriter, read: &Read) -> Result<(), ValueError> {
    match read {
        Read::Row { key, seen } => {
            out.write_tag_u8(0);
            out.write(key)?;
            out.write(seen)
        }
        Read::Range {
            low,
            high,
            part,
            count,
            newest,
        } => {
            out.write_tag_u8(1);
            out.write(low)?;
            out.write(high)?;
            out.write(part)?;
            out.write(&(*count, *newest))
        }
        Read::Output {
            target,
            row,
            seen,
            tolerant,
        } => {
            out.write_tag_u8(2);
            out.write(target)?;
            out.write(row)?;
            out.write(&(*seen, *tolerant))
        }
        Read::Region { region } => {
            out.write_tag_u8(3);
            out.write(&**region)
        }
    }
}

pub(super) fn get_read(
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
            Read::Range {
                low,
                high,
                part,
                count,
                newest,
            }
        }
        2 => {
            let (target, row) = (input.read()?, input.read()?);
            let (seen, tolerant) = input.read()?;
            Read::Output {
                target,
                row,
                seen,
                tolerant,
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
