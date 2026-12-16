//! Every blob derived state keeps alive. A settled record holds its
//! output, its anchor and each row it emitted as stored cells, so a
//! spilled field of any of them is reachable from the record alone: a
//! commit's replacements, and each branch head's settled parts.

use worth_value::BlobRef;

use super::delta::DerivedDelta;
use super::heads::BranchDerived;
use super::parts::ColdParts;
use super::persist::Settled;
use crate::rows::StoredCell;
use crate::schema::Produced;
use crate::Error;

fn produced(value: &Produced) -> impl Iterator<Item = &StoredCell> + '_ {
    let (output, emitted) = match value {
        Ok((output, emissions)) => (output.cell(), Some(&emissions.rows)),
        Err(_) => (None, None),
    };
    let emitted = emitted.into_iter().flat_map(|rows| rows.values());
    output
        .into_iter()
        .chain(emitted.flat_map(|aspects| aspects.values()))
}

impl Settled {
    /// Every cell the record stores.
    pub(super) fn cells(&self) -> impl Iterator<Item = &StoredCell> + '_ {
        produced(&self.value).chain(self.anchor.iter().flat_map(produced))
    }
}

impl DerivedDelta {
    /// Every cell the commit's new records store.
    pub(crate) fn settled_cells(&self) -> impl Iterator<Item = &StoredCell> + '_ {
        (self.changes.iter())
            .filter_map(|(_, (_, after))| after.as_ref())
            .flat_map(|(_, settled)| settled.cells())
    }

    /// Every blob the commit's replacements keep alive, the records it
    /// replaced included: an undo restores them.
    pub fn held_blobs(&self) -> impl Iterator<Item = &BlobRef> + '_ {
        (self.changes.iter())
            .flat_map(|(_, (before, after))| before.iter().chain(after))
            .flat_map(|(_, settled)| settled.cells())
            .flat_map(StoredCell::held_blobs)
    }
}

impl ColdParts {
    /// Hands `mark` every blob the settled parts keep alive.
    pub fn held_blobs(&self, mut mark: impl FnMut(&BlobRef)) -> Result<(), Error> {
        self.tree.visit(
            ..,
            |_| true,
            |_, settled| {
                let cells = settled.iter().flat_map(Settled::cells);
                cells.flat_map(StoredCell::held_blobs).for_each(&mut mark);
            },
        )?;
        Ok(())
    }
}

impl BranchDerived {
    /// Hands `mark` every blob the head's derived state keeps alive.
    pub fn held_blobs(&self, mut mark: impl FnMut(&BlobRef)) -> Result<(), Error> {
        match self {
            Self::Cold { parts, .. } => parts.held_blobs(mark),
            Self::Live { state, .. } => {
                let parts = state.export();
                let settled = parts
                    .nodes
                    .iter()
                    .filter_map(|(_, settled)| settled.as_ref());
                (settled.flat_map(Settled::cells))
                    .flat_map(StoredCell::held_blobs)
                    .for_each(&mut mark);
                Ok(())
            }
        }
    }
}
