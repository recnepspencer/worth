//! A head's settled derived parts on pages: a paged tree keyed by target,
//! each entry the target's settled state, plus canonical wire codecs for
//! settled outputs and their recorded reads.

use worth_id::{SchemaAspectId, Stamp};
use worth_ptree::PTree;
use worth_value::{
    ColumnReader, ColumnWriter, Error as ValueError, TypeFingerprint, WorthBinaryValue,
};

use super::fault::signal;
use super::footprint::Footprint;
use super::part::Part;
use super::persist::{Settled, Settlement};
use super::read_wire::{get_reads, put_reads, Decoded, Literals};
use super::state::{DerivedState, Target};
use crate::pages::{Incoming, Outgoing, PageCodec, PagedTreeStore};
use crate::regions::RowRegion;
use crate::rows::{RowKey, StoredCell};
use crate::schema::{
    Author, Disclosers, Fault, Produced, ProducerFailure, Refusal, StoredDerivedOutput,
};
use crate::Error;

/// Every target of a head with its settled state, on pages.
pub(crate) type PartsTree = PTree<Target, Part, Footprint, PagedTreeStore<Target, Part, Footprint>>;

impl WorthBinaryValue for Settled {
    const FINGERPRINT: TypeFingerprint =
        TypeFingerprint::__derived_new("worth.relational.derived_settled", 9)
            .__derived_field("changed", Stamp::FINGERPRINT)
            .__derived_field("emissions", crate::schema::Emissions::FINGERPRINT)
            .__derived_field("key", RowKey::FINGERPRINT)
            .__derived_field("region", RowRegion::FINGERPRINT)
            .__derived_field("value", StoredCell::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = 4;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), ValueError> {
        put_settled(out, self, &mut Literals::default())
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, ValueError> {
        get_settled(input, &mut Decoded::default())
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

/// Whether `produced` can be a settled output. A stop, a defect, or a failed or
/// denied read ends a producer before its later inputs, so what it recorded
/// is not all it reads.
fn settles(produced: &Produced) -> bool {
    match produced {
        Ok(_) => true,
        Err(failure) => settled_refusal(failure).is_some(),
    }
}

/// A keyed child settles rows or nothing, so whom its failure is told to has
/// no stored form.
fn settled_refusal(failure: &ProducerFailure) -> Option<&Refusal> {
    if let Fault::Refused(refusal) = &failure.fault
        && failure.disclosers == Disclosers::default()
    {
        return Some(refusal);
    }
    None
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
        Err(failure) => {
            let Some(refusal) = settled_refusal(failure) else {
                return Err(ValueError::NonCanonical {
                    reason: "a stop, a defect or a failed or denied read is never a settled output",
                });
            };
            let author = failure.author;
            out.write_tag_u8(2);
            out.write(&(author.subject, author.output.get()))?;
            out.write(refusal)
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
        2 => {
            let (subject, output): (_, u32) = input.read()?;
            Err(ProducerFailure {
                author: Author {
                    subject,
                    output: SchemaAspectId::new(output),
                },
                disclosers: Disclosers::default(),
                fault: Fault::Refused(input.read()?),
            })
        }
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

pub(super) fn put_settled(
    out: &mut ColumnWriter,
    settled: &Settled,
    literals: &mut Literals,
) -> Result<(), ValueError> {
    put_produced(out, &settled.value)?;
    out.write(&(settled.changed, settled.observed))?;
    put_reads(out, &settled.reads, literals)?;
    out.write(&settled.child)
}

pub(super) fn get_settled(
    input: &mut ColumnReader<'_>,
    decoded: &mut Decoded,
) -> Result<Settled, ValueError> {
    let value = get_produced(input)?;
    let (changed, observed) = input.read()?;
    let reads = get_reads(input, decoded)?;
    let child = input.read()?;
    Ok(Settled(std::sync::Arc::new(Settlement {
        value,
        changed,
        observed,
        reads,
        child,
    })))
}
