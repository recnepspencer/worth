//! What a derived producer may read beyond its own entity. Its output is
//! an aspect of its subject row, disclosed with that row, so it reads only
//! rows every audience of the subject also sees: the subject itself, and
//! the rows of the subject's co-disclosure class with the same owner
//! entity. Any other entity reads exactly as one that does not exist, and
//! nothing of it is read beyond the one owner edge that places it, so no
//! output carries what an audience of its subject is withheld, nor even
//! whether it is withheld.

use worth_id::EntityId;

use super::{DerivedReads, Unproduced};
use crate::rows::{out_range, NO_ITEM};

/// An entity's discloser: the owner entity every audience sees it with,
/// once the owner of the subject's is known.
type Discloser = Option<EntityId>;

impl DerivedReads<'_, '_> {
    /// Whether every audience of the subject also sees `entity`: it is the
    /// subject, or both belong to one owner entity of one class.
    pub(crate) fn disclosed_with_subject(&mut self, entity: EntityId) -> Result<bool, Unproduced> {
        if entity == self.subject {
            return Ok(true);
        }
        let Some(owner) = self.subject_discloser()? else {
            return Ok(false);
        };
        Ok(self.discloser(entity)? == Some(owner))
    }

    /// Whether a scan of `cluster` reads it: only the subject's own
    /// cluster is, which holds only rows of the subject's owner, as every
    /// commit checks; any other reads as empty. A subject of no class
    /// scans nothing: its schema refuses the scan.
    pub(crate) fn admit_cluster(&mut self, cluster: u64) -> Result<bool, Unproduced> {
        if self.subject_discloser()?.is_none() {
            return Err(Unproduced::refused(
                "a derived output scans its cluster only when its table is disclosed with an owner",
            ));
        }
        let subject = self.subject;
        Ok(self.placement(subject)?.map(|placement| placement.cluster) == Some(cluster))
    }

    fn subject_discloser(&mut self) -> Result<Discloser, Unproduced> {
        if let Some(known) = self.discloser_of_subject {
            return Ok(known);
        }
        let found = self.discloser(self.subject)?;
        self.discloser_of_subject = Some(found);
        Ok(found)
    }

    /// The owner entity `entity` is disclosed with: itself for a row of an
    /// owner table, the owner its one owner edge points at for a row of a
    /// child table, read as a tracked range, and `None` outside every
    /// class.
    fn discloser(&mut self, entity: EntityId) -> Result<Discloser, Unproduced> {
        let table = entity.table();
        let Some(child) = self.classes.child(table) else {
            return Ok(self.classes.class_of(table).map(|_| entity));
        };
        let mut owner = None;
        self.scan_keys(&out_range(entity, child.via), |key, _| {
            if key.item() != NO_ITEM {
                owner = owner.or(Some(key.item()));
            }
        })?;
        Ok(owner)
    }
}
