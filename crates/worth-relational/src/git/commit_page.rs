//! A retained commit as the graph's leaf page records it: its header,
//! effects and the roots of its snapshot, with its write log, row tree and
//! index trees reached through the page's links.

use std::sync::Arc;

use worth_id::{BranchId, CommitId, Stamp};
use worth_value::{
    ColumnReader, ColumnWriter, Error as ValueError, TypeFingerprint, WorthBinaryValue,
};

use super::history::{kind_of, kind_tag, CommitNode, Snapshot};
use super::Attribution;
use crate::indexes::{IndexSet, SlotWire};
use crate::pages::{put_tree, take_tree, Incoming, Outgoing, PageCodec, Spilled, TreeWire};
use crate::rows::RowSpace;
use crate::schema::InvariantSetDigest;
use crate::Error;

impl super::CommitGraph {
    pub const PAGE_FORMAT: TypeFingerprint =
        crate::pages::PagedTreeStore::<u64, Arc<CommitNode>, worth_ptree::Count>::NODE_FORMAT;
}

type RowsWire = TreeWire<(u64, Option<Stamp>)>;

pub struct CommitWire {
    id: [u8; 32],
    /// `(ordinal, (generation, (branch, (clock, undo_group))))`.
    header: (u64, (u64, (u64, (u64, u64)))),
    parents: Vec<[u8; 32]>,
    kind: u8,
    reconciled: [u8; 32],
    relation_epoch: [u8; 32],
    effects: Vec<u64>,
    meta: Attribution,
    /// The write log is always linked. Tag 1 adds its reversible derived delta.
    writes: u8,
    rows: RowsWire,
    indexes: (Vec<SlotWire>, TreeWire<u64>),
}

impl WorthBinaryValue for CommitWire {
    const FINGERPRINT: TypeFingerprint =
        TypeFingerprint::__derived_new("worth.relational.commit_page", 8)
            .__derived_field("id", <[u8; 32]>::FINGERPRINT)
            .__derived_field("parents", Vec::<[u8; 32]>::FINGERPRINT)
            .__derived_field("reconciled", <[u8; 32]>::FINGERPRINT)
            .__derived_field("relation_epoch", <[u8; 32]>::FINGERPRINT)
            .__derived_field("effects", Vec::<u64>::FINGERPRINT)
            .__derived_field("meta", Attribution::FINGERPRINT)
            .__derived_field("rows", RowsWire::FINGERPRINT)
            .__derived_field("indexes", <(Vec<SlotWire>, TreeWire<u64>)>::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = 32 + 40 + 4 + 1 + 32 + 32 + 4 + 1 + 1 + 1 + 4;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), ValueError> {
        out.write(&self.id)?;
        out.write(&self.header)?;
        out.write(&self.parents)?;
        out.write(&self.kind)?;
        out.write(&self.reconciled)?;
        out.write(&self.relation_epoch)?;
        out.write(&self.effects)?;
        out.write(&self.meta)?;
        out.write(&self.writes)?;
        out.write(&self.rows)?;
        out.write(&self.indexes)
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, ValueError> {
        Ok(Self {
            id: input.read()?,
            header: input.read()?,
            parents: input.read()?,
            kind: input.read()?,
            reconciled: input.read()?,
            relation_epoch: input.read()?,
            effects: input.read()?,
            meta: input.read()?,
            writes: input.read()?,
            rows: input.read()?,
            indexes: input.read()?,
        })
    }
}

impl PageCodec for Arc<CommitNode> {
    type Wire = CommitWire;

    fn wire(&self, out: &mut Outgoing<'_>) -> Result<CommitWire, Error> {
        Ok(CommitWire {
            id: self.id.to_bytes(),
            header: (
                self.ordinal,
                (
                    self.generation,
                    (self.branch.get(), (self.clock, self.undo_group)),
                ),
            ),
            parents: self
                .parents
                .iter()
                .map(|parent| parent.to_bytes())
                .collect(),
            kind: kind_tag(self.kind),
            reconciled: self.reconciled.to_bytes(),
            relation_epoch: self.relation_epoch.to_bytes(),
            effects: self.effects.clone(),
            meta: self.meta.clone(),
            writes: {
                self.writes.wire(out)?;
                if let Some(delta) = &self.derived_delta {
                    delta.wire(out)?;
                    1
                } else {
                    0
                }
            },
            rows: put_tree(self.snapshot.rows.tree(), out)?,
            indexes: self.snapshot.indexes.wire(out)?,
        })
    }

    fn unwire(wire: CommitWire, incoming: &mut Incoming<'_>) -> Result<Self, Error> {
        let (ordinal, (generation, (branch, (clock, undo_group)))) = wire.header;
        let writes = Spilled::unwire(0, incoming)?;
        let derived_delta = match wire.writes {
            0 => None,
            1 => Some(Spilled::unwire(0, incoming)?),
            _ => return Err(Error::Corrupt("commit log links")),
        };
        let rows = RowSpace::from_tree(take_tree(wire.rows, incoming)?);
        let indexes = IndexSet::unwire(wire.indexes, incoming)?;
        Ok(Arc::new(CommitNode {
            id: CommitId::from_bytes(wire.id),
            ordinal,
            parents: wire.parents.into_iter().map(CommitId::from_bytes).collect(),
            generation,
            branch: BranchId::new(branch),
            clock,
            kind: kind_of(wire.kind)?,
            undo_group,
            writes,
            derived_delta,
            effects: wire.effects,
            snapshot: Snapshot {
                rows,
                indexes,
                derived: None,
                gesture: None,
                derived_meta: None,
                sealed_changes: None,
            },
            reconciled: InvariantSetDigest::from_bytes(wire.reconciled),
            relation_epoch: CommitId::from_bytes(wire.relation_epoch),
            meta: wire.meta,
        }))
    }
}
