//! A checkpoint shares cold trees across heads and reopens every head cold.
use super::footprint::Footprint;
use super::heads::{BranchDerived, DerivedHeads};
use super::parts::ColdParts;
use super::postings::{PostingWire, Postings, INLINE};
use super::wave::{FootprintIndex, FootprintWire};
use crate::pages::{put_tree, take_tree, Incoming, Outgoing, PageCodec, TreeWire};
use crate::Error;
use worth_id::{BranchId, CommitId, Stamp};
use worth_value::{
    ColumnReader, ColumnWriter, Error as ValueError, TypeFingerprint, WorthBinaryValue,
};

type TargetWire = TreeWire<<Footprint as PageCodec>::Wire>;
pub struct HeadWire(
    u64,
    [u8; 32],
    Stamp,
    bool,
    Option<PostingWire>,
    TargetWire,
    Option<FootprintWire>,
);

impl WorthBinaryValue for HeadWire {
    // Tags 0/1 match the pre-B3 settled byte (0 = inline, 1 = postings);
    // tags 2/3 carry the deferred flag alongside the same two layouts.
    // Bit 2 adds a nonempty watch tree after the two B3 posting trees.
    // Without watches the next bytes still describe the target tree.
    const FINGERPRINT: TypeFingerprint =
        <(u64, ([u8; 32], ((Stamp, bool), TargetWire)))>::FINGERPRINT;
    const MIN_WIRE_BYTES: usize = 8 + 32 + Stamp::MIN_WIRE_BYTES + 2;
    fn encode(&self, out: &mut ColumnWriter) -> Result<(), ValueError> {
        out.write(&self.0)?;
        out.write(&self.1)?;
        out.write(&self.2)?;
        let watched = self.4.as_ref().is_some_and(|(_, _, tree)| tree.is_some());
        let tag = (u8::from(watched) << 2) | (u8::from(self.3) << 1) | u8::from(self.4.is_some());
        // Bit 3 appends the binding and two nonempty paged roots. Absent on older heads.
        out.write_tag_u8(tag | (u8::from(self.6.is_some()) << 3));
        if let Some((reverse, owners, watches)) = &self.4 {
            out.write(reverse)?;
            out.write(owners)?;
            if let Some(tree) = watches {
                out.write(tree)?;
            }
        }
        out.write(&self.5)?;
        if let Some(roots) = &self.6 {
            out.write(roots)?;
        }
        Ok(())
    }
    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, ValueError> {
        let branch = input.read()?;
        let head = input.read()?;
        let revision = input.read()?;
        let tag = input.read_tag_u8()?;
        if !matches!(tag & !8, 0..=3 | 5 | 7) {
            return Err(ValueError::OutOfRange {
                what: "derived head flags",
            });
        }
        let deferred = (tag & 2) != 0;
        let postings = if (tag & 1) != 0 {
            let reverse = input.read()?;
            let owners = input.read()?;
            let watches = if tag & 4 != 0 {
                Some(input.read()?)
            } else {
                None
            };
            Some((reverse, owners, watches))
        } else {
            None
        };
        let targets = input.read()?;
        let footprints = if tag & 8 == 0 {
            None
        } else {
            let wire: FootprintWire = input.read()?;
            if !matches!(wire, (_, (Some((n,count)), Some((m,_)))) if n != 0 && n == count && m >= n)
            {
                return Err(ValueError::OutOfRange {
                    what: "footprint roots",
                });
            }
            Some(wire)
        };
        Ok(Self(
            branch, head, revision, deferred, postings, targets, footprints,
        ))
    }
}

/// Persists every head's parts and records where they are.
pub fn put_heads(
    heads: &DerivedHeads,
    binding: Option<[u8; 32]>,
    out: &mut Outgoing<'_>,
) -> Result<Vec<HeadWire>, Error> {
    let mut wires = Vec::new();
    for (branch, entry) in heads.entries() {
        let parts = match entry {
            BranchDerived::Live { state, .. } => state.persisted(out.pages())?,
            BranchDerived::Cold { parts, .. } => parts.clone(),
        };
        let postings = if parts.tree.len() > INLINE {
            Some(
                parts
                    .postings
                    .as_ref()
                    .ok_or(Error::Corrupt("missing derived postings"))?
                    .wire(out)?,
            )
        } else {
            None
        };
        let tree = put_tree(&parts.tree, out)?;
        wires.push(HeadWire(
            branch.get(),
            entry.head().to_bytes(),
            parts.revision,
            parts.deferred,
            postings,
            tree,
            parts.footprints.wire(binding, out)?,
        ));
    }
    Ok(wires)
}

/// The heads a manifest recorded, every one cold.
pub fn take_heads(
    wires: Vec<HeadWire>,
    binding: Option<[u8; 32]>,
    incoming: &mut Incoming<'_>,
) -> Result<DerivedHeads, Error> {
    let mut entries = Vec::with_capacity(wires.len());
    let mut previous = None;
    for HeadWire(branch, head, revision, deferred, postings, tree, images) in wires {
        if previous.replace(branch).is_some_and(|last| last >= branch) {
            return Err(Error::Corrupt("derived head order"));
        }
        let parts = ColdParts {
            revision,
            deferred,
            postings: postings
                .map(|wire| Postings::take(wire, incoming))
                .transpose()?,
            tree: take_tree(tree, incoming)?,
            footprints: FootprintIndex::take(images, binding, incoming)?,
        };
        match &parts.postings {
            Some(index) if index.owners.len() != parts.tree.len() => {
                return Err(Error::Corrupt("derived producer count"))
            }
            None if parts.tree.len() > INLINE => {
                return Err(Error::Corrupt("missing derived postings"))
            }
            _ => {}
        }
        let head = CommitId::from_bytes(head);
        entries.push((BranchId::new(branch), BranchDerived::Cold { head, parts }));
    }
    Ok(DerivedHeads::from_entries(entries))
}
