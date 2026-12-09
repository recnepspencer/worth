//! A branch head's derived state as plain data, for a checkpoint: every
//! target, and for each settled one its output, change stamps and exactly
//! what it last read. Opening a checkpoint declares the targets afresh and
//! hydrates the settled ones through `worth-signal`, so a healthy head
//! reopens with no producer run; a part the rows contradict is refused by
//! the graph and its nodes simply settle again.

use std::collections::BTreeMap;

use worth_id::{EntityId, Stamp};
use worth_signal::{AspectMask, SettledNode, SettledParts, SettledRead, SettledShape};
use worth_signal::{EvaluationMode, NodeId};
use worth_value::{
    ColumnReader, ColumnWriter, Error as ValueError, TypeFingerprint, Value, WorthBinaryValue,
};

use super::state::{DerivedState, Produced, Target};
use crate::pages::{Incoming, Outgoing, PageCodec};
use crate::rows::{RowKey, RowSpace};
use crate::schema::{DerivedOutput, Schema};
use crate::Error;

/// Every target of a head and the settled state of those that had one.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DerivedParts {
    revision: Stamp,
    nodes: Vec<(Target, Option<Settled>)>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Settled {
    value: Produced,
    changed: Stamp,
    tolerant: Stamp,
    anchor: Option<Produced>,
    pub(super) reads: Vec<Read>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Read {
    Row {
        key: RowKey,
        present: bool,
    },
    Range {
        low: RowKey,
        high: RowKey,
        count: u64,
        newest: Option<Stamp>,
    },
}

impl DerivedState {
    /// Every target, with the settled state of each the graph can export.
    pub(crate) fn export(&self) -> DerivedParts {
        let parts = self.graph.export_settled();
        let settled: BTreeMap<NodeId, SettledNode<RowKey, Produced>> = parts
            .nodes
            .into_iter()
            .map(|node| (node.node, node))
            .collect();
        let mut nodes: Vec<_> = self
            .all_targets()
            .into_iter()
            .map(|(target, node)| (target, settled.get(&node).and_then(of_settled)))
            .collect();
        nodes.extend(
            self.deferred
                .iter()
                .map(|(target, settled)| (*target, Some(settled.clone()))),
        );
        nodes.sort_unstable_by_key(|(target, _)| *target);
        DerivedParts {
            revision: parts.revision,
            nodes,
        }
    }

    /// The head over `rows` that `parts` describe: every target declared,
    /// the settled ones hydrated. Parts the rows contradict are refused by
    /// the graph with no effect, leaving every node to settle again. A
    /// settled target whose reads sit on a page that cannot be read is
    /// deferred undeclared: its output still stands, and it settles again
    /// only once a commit touches what it read.
    pub(crate) fn hydrated(
        schema: &Schema,
        rows: &RowSpace,
        parts: &DerivedParts,
    ) -> Result<Self, Error> {
        let mut state = Self::fresh(rows)?;
        let mut nodes = Vec::new();
        for (target, settled) in &parts.nodes {
            match settled {
                Some(settled) if !readable(rows, settled) => {
                    state.defer(*target, settled.clone());
                }
                Some(settled) => {
                    let node = state.declare(schema, *target)?;
                    nodes.push(into_settled(node, settled, state.source));
                }
                None => {
                    state.declare(schema, *target)?;
                }
            }
        }
        let settled = SettledParts {
            revision: parts.revision,
            nodes,
        };
        if parts.revision >= state.revision() {
            let _refused_parts_settle_again = state.graph.hydrate_settled(settled);
        }
        Ok(state)
    }
}

/// Whether every row and range `settled` read can be read from `rows`.
fn readable(rows: &RowSpace, settled: &Settled) -> bool {
    settled.reads.iter().all(|read| match read {
        Read::Row { key, .. } => rows.get(key).is_ok(),
        Read::Range { low, high, .. } => rows.range_stamp(&(*low..=*high)).is_ok(),
    })
}

/// A node's settled state, if every read is one this crate records.
fn of_settled(node: &SettledNode<RowKey, Produced>) -> Option<Settled> {
    let reads = node
        .reads
        .iter()
        .map(|read| match read {
            SettledRead::Row {
                key,
                aspects,
                present,
                ..
            } if *aspects == AspectMask::ALL => Some(Read::Row {
                key: *key,
                present: *present,
            }),
            SettledRead::Range {
                low,
                high,
                count,
                newest,
                ..
            } => Some(Read::Range {
                low: *low,
                high: *high,
                count: *count,
                newest: *newest,
            }),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Settled {
        value: node.value.clone()?,
        changed: node.changed,
        tolerant: node.changed_beyond_tolerance,
        anchor: node.anchor.clone(),
        reads,
    })
}

fn into_settled(
    node: NodeId,
    settled: &Settled,
    source: worth_signal::SourceId,
) -> SettledNode<RowKey, Produced> {
    let reads = settled
        .reads
        .iter()
        .map(|read| match *read {
            Read::Row { key, present } => SettledRead::Row {
                source,
                key,
                aspects: AspectMask::ALL,
                present,
            },
            Read::Range {
                low,
                high,
                count,
                newest,
            } => SettledRead::Range {
                source,
                low,
                high,
                count,
                newest,
            },
        })
        .collect();
    SettledNode {
        node,
        shape: SettledShape::Derived {
            mode: EvaluationMode::Fresh,
            recipe: None,
        },
        value: Some(settled.value.clone()),
        changed: settled.changed,
        changed_beyond_tolerance: settled.tolerant,
        anchor: settled.anchor.clone(),
        reads,
    }
}

fn put_produced(out: &mut ColumnWriter, produced: &Produced) -> Result<(), ValueError> {
    match produced {
        Ok(DerivedOutput::Inline(fields)) => {
            out.write_tag_u8(0);
            out.write(&(fields.len() as u32))?;
            fields.iter().try_for_each(|field| out.write(field))
        }
        Ok(DerivedOutput::Blob(bytes)) => {
            out.write_tag_u8(1);
            out.write(bytes)
        }
        Err(reason) => {
            out.write_tag_u8(2);
            out.write(reason)
        }
    }
}

fn get_produced(input: &mut ColumnReader<'_>) -> Result<Produced, ValueError> {
    Ok(match input.read_tag_u8()? {
        0 => {
            let count: u32 = input.read()?;
            let mut fields = Vec::with_capacity((count as usize).min(64));
            for _ in 0..count {
                fields.push(input.read::<Value>()?);
            }
            Ok(DerivedOutput::Inline(fields))
        }
        1 => Ok(DerivedOutput::Blob(input.read()?)),
        2 => Err(input.read()?),
        _ => {
            return Err(ValueError::OutOfRange {
                what: "derived output tag",
            })
        }
    })
}

fn put_read(out: &mut ColumnWriter, read: &Read) -> Result<(), ValueError> {
    match read {
        Read::Row { key, present } => {
            out.write_tag_u8(0);
            out.write(key)?;
            out.write(present)
        }
        Read::Range {
            low,
            high,
            count,
            newest,
        } => {
            out.write_tag_u8(1);
            out.write(low)?;
            out.write(high)?;
            out.write(&(*count, *newest))
        }
    }
}

fn get_read(input: &mut ColumnReader<'_>) -> Result<Read, ValueError> {
    Ok(match input.read_tag_u8()? {
        0 => Read::Row {
            key: input.read()?,
            present: input.read()?,
        },
        1 => {
            let (low, high) = (input.read()?, input.read()?);
            let (count, newest) = input.read()?;
            Read::Range {
                low,
                high,
                count,
                newest,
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
    out.write(&(settled.reads.len() as u32))?;
    settled
        .reads
        .iter()
        .try_for_each(|read| put_read(out, read))
}

fn get_settled(input: &mut ColumnReader<'_>) -> Result<Settled, ValueError> {
    let value = get_produced(input)?;
    let (changed, tolerant) = input.read()?;
    let anchor = match input.read::<bool>()? {
        true => Some(get_produced(input)?),
        false => None,
    };
    let count: u32 = input.read()?;
    let mut reads = Vec::with_capacity((count as usize).min(64));
    for _ in 0..count {
        reads.push(get_read(input)?);
    }
    Ok(Settled {
        value,
        changed,
        tolerant,
        anchor,
        reads,
    })
}

impl WorthBinaryValue for DerivedParts {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::new("worth.relational.derived_parts", 1)
        .field("revision", Stamp::FINGERPRINT)
        .field("decl", u32::FINGERPRINT)
        .field("entity", EntityId::FINGERPRINT)
        .field("key", RowKey::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = 8;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), ValueError> {
        out.write(&self.revision)?;
        out.write(&(self.nodes.len() as u64))?;
        for ((decl, entity), settled) in &self.nodes {
            out.write(&(*decl, *entity))?;
            out.write(&settled.is_some())?;
            if let Some(settled) = settled {
                put_settled(out, settled)?;
            }
        }
        Ok(())
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, ValueError> {
        let revision = input.read()?;
        let count: u64 = input.read()?;
        let mut nodes = Vec::with_capacity((count as usize).min(1 << 12));
        for _ in 0..count {
            let target: (u32, EntityId) = input.read()?;
            let settled = match input.read::<bool>()? {
                true => Some(get_settled(input)?),
                false => None,
            };
            nodes.push((target, settled));
        }
        Ok(Self { revision, nodes })
    }
}

impl PageCodec for DerivedParts {
    type Wire = DerivedParts;

    fn wire(&self, _: &mut Outgoing<'_>) -> Result<DerivedParts, Error> {
        Ok(self.clone())
    }

    fn unwire(wire: DerivedParts, _: &mut Incoming<'_>) -> Result<Self, Error> {
        Ok(wire)
    }
}
