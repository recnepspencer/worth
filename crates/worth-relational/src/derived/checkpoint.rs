//! A checkpoint shares paged trees across heads and reopens every head in the
//! exact same [`BranchDerived`] representation used during warm commits.
use super::edge_store::{EdgeStoreWire, PagedEdgeStore};
use super::footprint::Footprint;
use super::heads::{BranchDerived, DerivedHeads};
use super::wave::{FootprintIndex, FootprintWire};
use crate::pages::{put_tree, take_tree, Incoming, Outgoing, PageCodec, TreeWire};
use crate::Error;
use worth_id::{BranchId, CommitId, Stamp};
use worth_value::{
    ColumnReader, ColumnWriter, Error as ValueError, TypeFingerprint, WorthBinaryValue,
};

type TargetWire = TreeWire<<Footprint as PageCodec>::Wire>;
pub struct DerivedHeadWire(
    u64,
    [u8; 32],
    Stamp,
    bool,
    bool,
    Option<EdgeStoreWire>,
    TargetWire,
    Option<FootprintWire>,
);

impl WorthBinaryValue for DerivedHeadWire {
    // Bit 0 says the three reverse-edge trees follow, bit 1 that some target is
    // deferred, bit 2 that WAL replacements must stay explicit. Bits 3 and 4
    // select the compact or staged footprint directory.
    const FINGERPRINT: TypeFingerprint =
        <(u64, ([u8; 32], ((Stamp, bool), TargetWire)))>::FINGERPRINT
            .__derived_field("replayable", bool::FINGERPRINT)
            .__derived_field("reverse", PagedEdgeStore::REVERSE_FORMAT)
            .__derived_field("regions", PagedEdgeStore::REGION_FORMAT);
    const MIN_WIRE_BYTES: usize = 8 + 32 + Stamp::MIN_WIRE_BYTES + 2;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), ValueError> {
        let Self(branch, head, revision, deferred, replayable, edges, targets, footprints) = self;
        out.write(branch)?;
        out.write(head)?;
        out.write(revision)?;
        let tag =
            (u8::from(!*replayable) << 2) | (u8::from(*deferred) << 1) | u8::from(edges.is_some());
        out.write_tag_u8(tag | footprints.as_ref().map_or(0, FootprintWire::tag));
        if let Some((reverse, owners, regions)) = edges {
            out.write(reverse)?;
            out.write(owners)?;
            out.write(regions)?;
        }
        out.write(targets)?;
        if let Some(roots) = footprints {
            roots.encode(out)?;
        }
        Ok(())
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, ValueError> {
        let branch = input.read()?;
        let head = input.read()?;
        let revision = input.read()?;
        let tag = input.read_tag_u8()?;
        if tag & 24 == 24 || !matches!(tag & !24, 0..=7) {
            return Err(ValueError::OutOfRange {
                what: "derived head flags",
            });
        }
        let deferred = (tag & 2) != 0;
        let replayable = (tag & 4) == 0;
        let edges = if (tag & 1) != 0 {
            Some((input.read()?, input.read()?, input.read()?))
        } else {
            None
        };
        let targets = input.read()?;
        let footprints = FootprintWire::decode(tag & 24, input)?;
        Ok(Self(
            branch, head, revision, deferred, replayable, edges, targets, footprints,
        ))
    }
}

/// Persists every head's paged derived state.
pub fn put_heads(
    heads: &DerivedHeads,
    binding: Option<[u8; 32]>,
    out: &mut Outgoing<'_>,
) -> Result<Vec<DerivedHeadWire>, Error> {
    let mut wires = Vec::new();
    for (branch, entry) in heads.entries() {
        let edges = if entry.tree.is_empty() {
            None
        } else {
            Some(entry.edges.wire(out)?)
        };
        let tree = put_tree(&entry.tree, out)?;
        wires.push(DerivedHeadWire(
            branch.get(),
            entry.head.to_bytes(),
            entry.revision,
            entry.deferred,
            entry.replayable,
            edges,
            tree,
            entry.footprints.wire(binding, out)?,
        ));
    }
    Ok(wires)
}

/// Restores every branch head recorded in a checkpoint manifest.
pub fn take_heads(
    wires: Vec<DerivedHeadWire>,
    binding: Option<[u8; 32]>,
    incoming: &mut Incoming<'_>,
) -> Result<DerivedHeads, Error> {
    let mut entries = Vec::with_capacity(wires.len());
    let mut previous = None;
    for DerivedHeadWire(branch, head, revision, deferred, replayable, edges, tree, images) in wires
    {
        if previous.replace(branch).is_some_and(|last| last >= branch) {
            return Err(Error::Corrupt("derived head order"));
        }
        let edges = match edges {
            Some(wire) => PagedEdgeStore::take(wire, incoming)?,
            None => PagedEdgeStore::new(incoming.pages()),
        };
        let tree = take_tree(tree, incoming)?;
        if edges.owners.len() != tree.len() {
            return Err(Error::Corrupt("derived producer count"));
        }
        let derived = BranchDerived {
            replayable,
            gesture: None,
            head: CommitId::from_bytes(head),
            revision,
            deferred,
            tree,
            edges,
            footprints: FootprintIndex::take(images, binding, incoming)?,
        };
        entries.push((BranchId::new(branch), derived));
    }
    Ok(DerivedHeads::from_entries(entries))
}
