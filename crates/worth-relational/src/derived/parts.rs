//! A head's settled derived parts on pages: a paged tree keyed by target,
//! each entry the target's settled state or none. A checkpoint writes only
//! the targets whose settled state changed since the tree a head was last
//! persisted as or hydrated from, so unchanged targets, and forks of one
//! head, share every cold page.

use worth_id::{u32_to_usize, Stamp};
use worth_ptree::{Edit, PTree};
use worth_value::{
    ColumnReader, ColumnWriter, Error as ValueError, InlineBytes, TypeFingerprint, Value,
    WorthBinaryValue,
};

use super::footprint::Footprint;
use super::persist::{DerivedParts, Read, Settled};
use super::state::{DerivedState, Target};
use super::wave::FootprintIndex;
use crate::pages::{Incoming, Outgoing, PageCodec, PagedTreeStore, Pages};
use crate::rows::{LoggedWrite, RowKey, RowSpace};
use crate::schema::{DerivedOutput, Produced, ProducerFailure, Schema};
use crate::Error;

/// Every target of a head with its settled state, on pages.
pub(crate) type PartsTree =
    PTree<Target, Option<Settled>, Footprint, PagedTreeStore<Target, Option<Settled>, Footprint>>;

/// A head's persisted parts: the graph revision they were settled at and
/// the tree of every target.
#[derive(Clone)]
pub struct ColdParts {
    pub(crate) revision: Stamp,
    pub(crate) deferred: bool,
    pub(crate) tree: PartsTree,
    // Branches share paths. Checkpoints keep the forward images only.
    pub(crate) footprints: super::wave::FootprintIndex,
    pub(super) postings: Option<super::postings::Postings>,
}

impl ColdParts {
    /// The head over `rows` these parts describe, standing on them.
    pub(super) fn hydrated(&self, schema: &Schema, rows: &RowSpace) -> Result<DerivedState, Error> {
        let parts = DerivedParts {
            revision: self.revision,
            nodes: self.entries()?,
        };
        let mut state = DerivedState::hydrated(schema, rows, &parts)?;
        state.footprints = self.footprints.clone();
        Ok(state)
    }

    /// Every entry, in target order, loading each page once.
    pub(super) fn entries(&self) -> Result<Vec<(Target, Option<Settled>)>, Error> {
        let mut entries = Vec::with_capacity(self.tree.len());
        self.tree.visit(
            ..,
            |_| true,
            |target, settled| entries.push((*target, settled.clone())),
        )?;
        Ok(entries)
    }

    /// Carry the scheduling index over one commit's `writes` to `rows`. A
    /// settlement hands over the index it already synced; cold, replayed
    /// and history moves reproject only the roots the writes moved.
    pub(crate) fn advance_footprints(
        &mut self,
        schema: &Schema,
        rows: &RowSpace,
        writes: &[LoggedWrite],
        settled: Option<FootprintIndex>,
    ) -> Result<(), Error> {
        match settled {
            Some(index) => self.footprints = index,
            None => {
                let keys = writes.iter().map(|w| w.key);
                self.footprints
                    .sync_keys(schema, rows, keys, None, &|_| Ok(true))?;
            }
        }
        Ok(())
    }
}

impl DerivedState {
    pub(crate) fn persisted(&self, pages: &Pages) -> Result<ColdParts, Error> {
        let mut entries = Vec::new();
        for (target, settled) in self.export().nodes {
            let key = match self.node_of(target).and_then(|node| self.output_of(node)) {
                Some(key) => key,
                None => match self.deferred.get(&target) {
                    Some(held) => match held.output {
                        Some(key) => key,
                        None => return Err(Error::Store(held.fault.clone())),
                    },
                    None => return Err(Error::Corrupt("missing output key")),
                },
            };
            let part = settled.ok_or(Error::Corrupt("unsettled derived head"))?;
            entries.push((target, (None, Some((key, part)))));
        }
        let mut parts = ColdParts::empty(pages);
        parts.footprints = self.footprints.clone();
        parts.deferred = !self.deferred.is_empty();
        parts.apply(&entries, true, self.revision())?;
        Ok(parts)
    }
}

impl ColdParts {
    pub(super) fn empty(pages: &Pages) -> Self {
        Self {
            revision: Stamp::ZERO,
            deferred: false,
            footprints: super::wave::FootprintIndex::new(pages),
            tree: PTree::new(PagedTreeStore::over(pages)),
            postings: Some(super::postings::Postings::new(pages)),
        }
    }
    pub(super) fn apply(
        &mut self,
        changes: &[super::delta::Replacement],
        forward: bool,
        revision: Stamp,
    ) -> Result<(), Error> {
        self.revision = revision;
        if changes.is_empty() {
            return Ok(());
        }
        self.postings
            .as_mut()
            .ok_or(Error::Corrupt("missing derived index"))?
            .edit(changes, forward)?;
        self.tree = self
            .tree
            .edit_batch(changes.iter().map(|(target, (before, after))| {
                match if forward { after } else { before } {
                    Some((_, part)) => Edit::Put(*target, Some(part.clone())),
                    None => Edit::Remove(*target),
                }
            }))?;
        if self
            .postings
            .as_ref()
            .is_none_or(|p| p.owners.len() != self.tree.len())
        {
            return Err(Error::Corrupt("derived producer count"));
        }
        Ok(())
    }
}

impl WorthBinaryValue for Settled {
    const FINGERPRINT: TypeFingerprint =
        TypeFingerprint::new("worth.relational.derived_settled", 2)
            .field("changed", Stamp::FINGERPRINT)
            .field("key", RowKey::FINGERPRINT)
            .field("value", Value::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = 4;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), ValueError> {
        put_settled(out, self)
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, ValueError> {
        get_settled(input)
    }
}

impl PageCodec for Option<Settled> {
    type Wire = Option<Settled>;

    fn wire(&self, _: &mut Outgoing<'_>) -> Result<Option<Settled>, Error> {
        Ok(self.clone())
    }

    fn unwire(wire: Option<Settled>, _: &mut Incoming<'_>) -> Result<Self, Error> {
        Ok(wire)
    }
}

fn put_produced(out: &mut ColumnWriter, produced: &Produced) -> Result<(), ValueError> {
    match produced {
        Ok((DerivedOutput::Inline(fields), rows)) => {
            if rows.is_empty() {
                out.write_tag_u8(0);
            } else {
                out.write_tag_u8(4);
                out.write(rows)?;
            }
            out.write(&wire_count(fields.len(), "derived output field count")?)?;
            fields.iter().try_for_each(|field| out.write(field))
        }
        Ok((DerivedOutput::Blob(bytes), rows)) => {
            if rows.is_empty() {
                out.write_tag_u8(1);
            } else {
                out.write_tag_u8(5);
                out.write(rows)?;
            }
            // A payload spends bytes, not one collection item per byte.
            out.write(&InlineBytes::try_new(bytes.as_slice())?)
        }
        Err(ProducerFailure::Store(_)) => Err(ValueError::NonCanonical {
            reason: "a failed store read is never a settled output",
        }),
        Err(ProducerFailure::Refused(reason)) => {
            out.write_tag_u8(2);
            out.write(reason)
        }
        Ok((DerivedOutput::Absent, rows)) => {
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
    let read_fields = |input: &mut ColumnReader<'_>| -> Result<Vec<Value>, ValueError> {
        let count: u32 = input.read()?;
        let mut fields = Vec::with_capacity(u32_to_usize(count).min(64));
        for _ in 0..count {
            fields.push(input.read::<Value>()?);
        }
        Ok(fields)
    };
    Ok(match input.read_tag_u8()? {
        0 => Ok((
            DerivedOutput::Inline(read_fields(input)?),
            Default::default(),
        )),
        1 => Ok((
            DerivedOutput::Blob(input.read::<InlineBytes>()?.as_bytes().to_vec()),
            Default::default(),
        )),
        2 => Err(ProducerFailure::Refused(input.read()?)),
        3 => Ok((DerivedOutput::Absent, Default::default())),
        4 => {
            let rows = read_rows(input)?;
            Ok((DerivedOutput::Inline(read_fields(input)?), rows))
        }
        5 => {
            let rows = read_rows(input)?;
            Ok((
                DerivedOutput::Blob(input.read::<InlineBytes>()?.as_bytes().to_vec()),
                rows,
            ))
        }
        6 => Ok((DerivedOutput::Absent, read_rows(input)?)),
        _ => {
            return Err(ValueError::OutOfRange {
                what: "derived output tag",
            })
        }
    })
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
    }
}

fn get_read(input: &mut ColumnReader<'_>, tag: u8) -> Result<Read, ValueError> {
    Ok(match tag {
        0 => Read::Row {
            key: input.read()?,
            seen: input.read()?,
        },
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
        _ => {
            return Err(ValueError::OutOfRange {
                what: "derived read tag",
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
    // Preserve the compact representation of graphs with no index reads.
    let count = settled.reads.len().saturating_add(settled.watches.len());
    out.write(&wire_count(count, "derived read count")?)?;
    for watch in &settled.watches {
        out.write_tag_u8(3);
        out.write(watch)?;
    }
    settled
        .reads
        .iter()
        .try_for_each(|read| put_read(out, read))
}

/// `len` as the `u32` count the wire carries; a longer list cannot be written.
fn wire_count(len: usize, what: &'static str) -> Result<u32, ValueError> {
    u32::try_from(len).map_err(|_| ValueError::OutOfRange { what })
}

fn get_settled(input: &mut ColumnReader<'_>) -> Result<Settled, ValueError> {
    let mut watches = Vec::new();
    let value = get_produced(input)?;
    let (changed, tolerant) = input.read()?;
    let anchor = match input.read::<bool>()? {
        true => Some(get_produced(input)?),
        false => None,
    };
    let count: u32 = input.read()?;
    let mut reads = Vec::with_capacity(u32_to_usize(count).min(64));
    for _ in 0..count {
        match input.read_tag_u8()? {
            3 if reads.is_empty() => watches.push(input.read()?),
            tag => reads.push(get_read(input, tag)?),
        }
    }
    Ok(Settled {
        watches,
        value,
        changed,
        tolerant,
        anchor,
        reads,
    })
}
