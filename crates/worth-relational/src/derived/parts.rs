//! A head's settled derived parts on pages: a paged tree keyed by target,
//! each entry the target's settled state, plus canonical wire codecs for
//! settled outputs and their recorded reads.

use worth_id::{u32_to_usize, Stamp};
use worth_ptree::PTree;
use worth_value::{
    ColumnReader, ColumnWriter, Error as ValueError, TypeFingerprint, WorthBinaryValue,
};

use super::fault::signal;
use super::footprint::Footprint;
use super::part::Part;
use super::persist::{Settled, Settlement};
use super::read_wire::{get_read, put_reads};
use super::state::{DerivedState, Target};
use crate::pages::{Incoming, Outgoing, PageCodec, PagedTreeStore};
use crate::regions::RowRegion;
use crate::rows::{RowKey, StoredCell};
use crate::schema::{Produced, ProducerFailure, StoredDerivedOutput};
use crate::Error;

/// Every target of a head with its settled state, on pages.
pub(crate) type PartsTree = PTree<Target, Part, Footprint, PagedTreeStore<Target, Part, Footprint>>;

impl WorthBinaryValue for Settled {
    const FINGERPRINT: TypeFingerprint =
        TypeFingerprint::__derived_new("worth.relational.derived_settled", 6)
            .__derived_field("changed", Stamp::FINGERPRINT)
            .__derived_field("emissions", crate::schema::Emissions::FINGERPRINT)
            .__derived_field("key", RowKey::FINGERPRINT)
            .__derived_field("region", RowRegion::FINGERPRINT)
            .__derived_field("value", StoredCell::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = 4;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), ValueError> {
        put_settled(out, self)
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, ValueError> {
        get_settled(input)
    }
}

impl PageCodec for Settled {
    type Wire = Settled;

    fn wire(&self, _: &mut Outgoing<'_>) -> Result<Settled, Error> {
        Ok(self.clone())
    }

    fn unwire(wire: Settled, _: &mut Incoming<'_>) -> Result<Self, Error> {
        Ok(wire)
    }
}

/// Whether `produced` can be a settled output. A stop, or a failed, denied or
/// out-of-order read, ends a producer before its later inputs, so what it
/// recorded is not all it reads.
fn settles(produced: &Produced) -> bool {
    match produced {
        Ok(_) | Err(ProducerFailure::Refused(_)) => true,
        Err(
            ProducerFailure::Stopped(_)
            | ProducerFailure::Store(_)
            | ProducerFailure::Undisclosed
            | ProducerFailure::Order(_),
        ) => false,
    }
}

impl DerivedState {
    /// Whether every output this graph holds is a settled one.
    pub(crate) fn all_settled(&self) -> Result<bool, Error> {
        for (_, node) in self.all_targets() {
            if !self.graph.peek(node).map_err(signal)?.is_none_or(settles) {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

fn put_produced(out: &mut ColumnWriter, produced: &Produced) -> Result<(), ValueError> {
    match produced {
        Ok((StoredDerivedOutput::Inline(fields), rows)) => {
            if rows.is_empty() {
                out.write_tag_u8(0);
            } else {
                out.write_tag_u8(4);
                out.write(rows)?;
            }
            out.write(fields)
        }
        Err(
            ProducerFailure::Stopped(_)
            | ProducerFailure::Store(_)
            | ProducerFailure::Undisclosed
            | ProducerFailure::Order(_),
        ) => Err(ValueError::NonCanonical {
            reason: "a stop or a failed, denied or out-of-order read is never a settled output",
        }),
        Err(ProducerFailure::Refused(reason)) => {
            out.write_tag_u8(2);
            out.write(reason)
        }
        Ok((StoredDerivedOutput::Absent, rows)) => {
            if rows.is_empty() {
                out.write_tag_u8(3);
                Ok(())
            } else {
                out.write_tag_u8(6);
                out.write(rows)
            }
        }
    }
}

fn get_produced(input: &mut ColumnReader<'_>) -> Result<Produced, ValueError> {
    let read_rows = |input: &mut ColumnReader<'_>| -> Result<crate::schema::Emissions, ValueError> {
        let rows: crate::schema::Emissions = input.read()?;
        if rows.is_empty() {
            return Err(ValueError::NonCanonical {
                reason: "empty emissions must use the compact derived output tag",
            });
        }
        Ok(rows)
    };
    Ok(match input.read_tag_u8()? {
        0 => Ok((
            StoredDerivedOutput::Inline(input.read()?),
            Default::default(),
        )),
        2 => Err(ProducerFailure::Refused(input.read()?)),
        3 => Ok((StoredDerivedOutput::Absent, Default::default())),
        4 => {
            let rows = read_rows(input)?;
            Ok((StoredDerivedOutput::Inline(input.read()?), rows))
        }
        6 => Ok((StoredDerivedOutput::Absent, read_rows(input)?)),
        _ => {
            return Err(ValueError::OutOfRange {
                what: "derived output tag",
            })
        }
    })
}

fn put_settled(out: &mut ColumnWriter, settled: &Settled) -> Result<(), ValueError> {
    put_produced(out, &settled.value)?;
    out.write(&(settled.changed, settled.tolerant))?;
    out.write(&settled.anchor.is_some())?;
    if let Some(anchor) = &settled.anchor {
        put_produced(out, anchor)?;
    }
    out.write(&wire_count(settled.reads.len(), "derived read count")?)?;
    put_reads(out, &settled.reads)?;
    out.write(&settled.child)
}

/// `len` as the `u32` count the wire carries; a longer list cannot be written.
fn wire_count(len: usize, what: &'static str) -> Result<u32, ValueError> {
    u32::try_from(len).map_err(|_| ValueError::OutOfRange { what })
}

fn get_settled(input: &mut ColumnReader<'_>) -> Result<Settled, ValueError> {
    let value = get_produced(input)?;
    let (changed, tolerant) = input.read()?;
    let anchor = match input.read::<bool>()? {
        true => Some(get_produced(input)?),
        false => None,
    };
    let count: u32 = input.read()?;
    let mut reads = Vec::with_capacity(u32_to_usize(count).min(64));
    for _ in 0..count {
        let tag = input.read_tag_u8()?;
        reads.push(get_read(input, tag, reads.last())?);
    }
    reads.shrink_to_fit();
    let child = input.read()?;
    Ok(Settled(std::sync::Arc::new(Settlement {
        value,
        changed,
        tolerant,
        anchor,
        reads,
        child,
    })))
}
