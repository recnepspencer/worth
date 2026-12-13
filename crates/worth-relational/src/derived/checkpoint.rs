//! A checkpoint shares cold trees across heads and reopens every head cold.
use super::footprint::Footprint;
use super::heads::{BranchDerived, DerivedHeads};
use super::parts::ColdParts;
use super::postings::{PostingWire, Postings, INLINE};
use crate::pages::{put_tree, take_tree, Incoming, Outgoing, PageCodec, TreeWire};
use crate::Error;
use worth_id::{BranchId, CommitId, Stamp};
use worth_value::{
    ColumnReader, ColumnWriter, Error as ValueError, TypeFingerprint, WorthBinaryValue,
};

type TargetWire = TreeWire<<Footprint as PageCodec>::Wire>;
pub(crate) struct HeadWire(u64, [u8; 32], Stamp, Option<PostingWire>, TargetWire);

impl WorthBinaryValue for HeadWire {
    // The single-leaf encoding has no separate index. The following tag
    // occupies the original deferred flag's byte (settled = 0).
    const FINGERPRINT: TypeFingerprint =
        <(u64, ([u8; 32], ((Stamp, bool), TargetWire)))>::FINGERPRINT;
    const MIN_WIRE_BYTES: usize = 8 + 32 + Stamp::MIN_WIRE_BYTES + 2;
    fn encode(&self, out: &mut ColumnWriter) -> Result<(), ValueError> {
        out.write(&self.0)?;
        out.write(&self.1)?;
        out.write(&self.2)?;
        out.write(&self.3)?;
        out.write(&self.4)
    }
    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, ValueError> {
        Ok(Self(
            input.read()?,
            input.read()?,
            input.read()?,
            input.read()?,
            input.read()?,
        ))
    }
}

/// Persists every head's parts and records where they are.
pub(crate) fn put_heads(
    heads: &DerivedHeads,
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
            postings,
            tree,
        ));
    }
    Ok(wires)
}

/// The heads a manifest recorded, every one cold.
pub(crate) fn take_heads(
    wires: Vec<HeadWire>,
    incoming: &mut Incoming<'_>,
) -> Result<DerivedHeads, Error> {
    let mut entries = Vec::with_capacity(wires.len());
    let mut previous = None;
    for HeadWire(branch, head, revision, postings, tree) in wires {
        if previous.replace(branch).is_some_and(|last| last >= branch) {
            return Err(Error::Corrupt("derived head order"));
        }
        let parts = ColdParts {
            revision,
            postings: postings
                .map(|wire| Postings::take(wire, incoming))
                .transpose()?,
            tree: take_tree(tree, incoming)?,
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
