//! A head's settled derived parts on pages: a paged tree keyed by target,
//! each entry the target's settled state. A checkpoint writes only
//! the targets whose settled state changed since the tree a head was last
//! persisted as or hydrated from, so unchanged targets, and forks of one
//! head, share every cold page.

use worth_id::{u32_to_usize, Stamp};
use worth_ptree::{Edit, PTree};
use worth_value::{
    ColumnReader, ColumnWriter, Error as ValueError, TypeFingerprint, WorthBinaryValue,
};

use super::footprint::Footprint;
use super::part::Part;
use super::persist::{DerivedParts, Settled, Settlement};
use super::read_wire::{get_read, put_reads};
use super::state::{DerivedState, Target};
use super::wave::FootprintIndex;
use crate::pages::{Incoming, Outgoing, PageCodec, PagedTreeStore, Pages};
use crate::regions::RowRegion;
use crate::rows::{RowKey, RowSpace, StoredCell};
use crate::schema::{Produced, ProducerFailure, Schema, StoredDerivedOutput};
use crate::Error;

/// Every target of a head with its settled state, on pages.
pub(crate) type PartsTree = PTree<Target, Part, Footprint, PagedTreeStore<Target, Part, Footprint>>;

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
        self.visit_settled(|target, settled| entries.push((target, Some(settled))))?;
        Ok(entries)
    }

    pub(super) fn visit_settled(&self, mut each: impl FnMut(Target, Settled)) -> Result<(), Error> {
        let mut result = Ok(());
        self.tree.visit_while(.., false, |target, part| {
            result = part.load().map(|settled| each(*target, settled));
            result.is_ok()
        })?;
        result
    }

    /// Carry the scheduling index over one commit's `writes` to `rows`. A
    /// settlement hands over the index it already synced; cold, replayed
    /// and history moves reproject only the roots the writes moved.
    pub(crate) fn advance_footprints(
        &mut self,
        schema: &Schema,
        rows: &RowSpace,
        keys: impl IntoIterator<Item = RowKey>,
        settled: Option<FootprintIndex>,
    ) -> Result<(), Error> {
        match settled {
            Some(index) => self.footprints = index,
            None => {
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
                    Some((_, part)) => Edit::Put(*target, Part::new(part.clone())),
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
        TypeFingerprint::__derived_new("worth.relational.derived_settled", 5)
            .__derived_field("changed", Stamp::FINGERPRINT)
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
            ProducerFailure::Store(_) | ProducerFailure::Undisclosed | ProducerFailure::Order(_),
        ) => Err(ValueError::NonCanonical {
            reason: "a failed, denied or out-of-order read is never a settled output",
        }),
        Err(ProducerFailure::Refused(reason)) => {
            out.write_tag_u8(2);
            out.write(reason)
        }
        Ok((StoredDerivedOutput::Absent, rows)) if !rows.decisions.is_empty() => {
            out.write_tag_u8(7);
            out.write(rows)?;
            out.write(&rows.decisions)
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
        7 => {
            let mut rows: crate::schema::Emissions = input.read()?;
            rows.decisions = input.read()?;
            if rows.decisions.is_empty() {
                return Err(ValueError::NonCanonical {
                    reason: "empty callback observations",
                });
            }
            Ok((StoredDerivedOutput::Absent, rows))
        }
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
    put_reads(out, &settled.reads)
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
    Ok(Settled(std::sync::Arc::new(Settlement {
        value,
        changed,
        tolerant,
        anchor,
        reads,
    })))
}
