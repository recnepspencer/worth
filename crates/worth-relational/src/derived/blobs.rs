//! Every blob derived state keeps alive. A settled record holds its
//! output, its anchor and each row it emitted as stored cells, so a
//! spilled field of any of them is reachable from the record alone: a
//! commit's replacements, and each branch head's settled parts.

use worth_value::BlobRef;

use super::delta::DerivedDelta;
use super::heads::BranchDerived;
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

    pub(crate) fn logged_cells(&self) -> impl Iterator<Item = &StoredCell> + '_ {
        self.changes
            .iter()
            .filter(|(target, _)| self.logged(target))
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

impl BranchDerived {
    /// Hands `mark` every blob the head's derived state keeps alive.
    pub fn held_blobs(&self, mut mark: impl FnMut(&BlobRef)) -> Result<(), Error> {
        self.visit_settled(|_, settled| {
            settled
                .cells()
                .flat_map(StoredCell::held_blobs)
                .for_each(&mut mark);
        })
    }
}

impl Settled {
    fn resident_spills(&self) -> bool {
        self.cells().any(|cell| cell.unflushed().next().is_some())
    }

    pub(super) fn release_spills(&mut self) {
        if !self.resident_spills() {
            return;
        }
        let settled = std::sync::Arc::make_mut(&mut self.0);
        for (output, emitted) in std::iter::once(&mut settled.value)
            .chain(&mut settled.anchor)
            .flatten()
        {
            if let crate::schema::StoredDerivedOutput::Inline(cell) = output
                && let Some(cold) = cell.released()
            {
                *cell = cold;
            }
            for fields in emitted.rows.values_mut() {
                if fields.values().any(|c| c.unflushed().next().is_some()) {
                    for cell in fields.values_mut() {
                        if let Some(cold) = cell.released() {
                            *cell = cold;
                        }
                    }
                }
            }
        }
    }
}

impl DerivedDelta {
    /// Retained undo parts and the new head share the released images.
    pub(crate) fn release_spills(&mut self) {
        if !self.settled_cells().any(|c| c.unflushed().next().is_some()) {
            return;
        }
        for (_, (_, after)) in std::sync::Arc::make_mut(&mut self.changes) {
            if let Some((_, settled)) = after {
                settled.release_spills();
            }
        }
    }
}
