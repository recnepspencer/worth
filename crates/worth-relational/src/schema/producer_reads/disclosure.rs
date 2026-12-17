//! What a derived producer may read. Its output is an aspect of its
//! subject row, disclosed with that row under the output's own field
//! policies, so it reads only what every audience of that output sees.
//!
//! Rows: the subject itself, and the rows of the subject's co-disclosure
//! class with the same owner entity. Any other entity reads exactly as one
//! that does not exist, and nothing of it is read beyond whether it holds
//! the one owner edge into the subject's owner: a single edge key, absent
//! for every entity of another owner or none, however that entity moves
//! between them. So no output carries what an audience of its subject is
//! withheld, nor even whether it is withheld, and no write to an entity
//! outside the subject's owner wakes it.
//!
//! Fields: an aspect only when every policy of its fields is dominated by
//! every policy of the output's fields, as the verified
//! [`FieldPolicy::fed`] folds them, and none of them is secret. The
//! answer is the schema's alone, never the rows', so a read of any other
//! aspect refuses the producer whatever the rows hold.

use worth_authz::FieldPolicy;
use worth_id::{EntityId, SchemaAspectId};

use super::{DerivedReads, Unproduced};
use crate::rows::{out_key, out_range, NO_ITEM};

/// An entity's discloser: the owner entity every audience sees it with,
/// once the owner of the subject's is known.
type Discloser = Option<EntityId>;

impl DerivedReads<'_, '_> {
    /// Whether every audience of the subject also sees `entity`: it is the
    /// subject, or both belong to one owner entity of one class. Of another
    /// entity only the tracked edge key from it into the subject's owner is
    /// read, never its own edges, which the commit that checks each child
    /// has one owner edge keeps to at most one.
    pub(crate) fn disclosed_with_subject(&mut self, entity: EntityId) -> Result<bool, Unproduced> {
        if entity == self.subject {
            return Ok(true);
        }
        let Some(owner) = self.subject_discloser()? else {
            return Ok(false);
        };
        let Some(child) = self.schema.classes().child(entity.table()) else {
            return Ok(entity == owner);
        };
        if child.owner != owner.table() {
            return Ok(false);
        }
        Ok(self.tracked(&out_key(entity, child.via, owner))?.is_some())
    }

    /// Whether a scan of `cluster` reads it: only the subject's own
    /// cluster is, which holds only rows of the subject's owner, as every
    /// commit checks; any other reads as empty. A subject of no class
    /// scans nothing: its schema refuses the scan.
    pub(super) fn admit_cluster(&mut self, cluster: u64) -> Result<bool, Unproduced> {
        if self.subject_discloser()?.is_none() {
            return Err(Unproduced::refused(
                "a derived output scans its cluster only when its table is disclosed with an owner",
            ));
        }
        let subject = self.subject;
        Ok(self.placement(subject)?.map(|placement| placement.cluster) == Some(cluster))
    }

    /// Refuses a read of `aspect` unless every audience of the output may
    /// see every field of it: for each field policy `p_in` of `aspect` and
    /// each `p_out` of the output, the output fed by both discloses as
    /// `p_out` alone. An output of no fields still shows whether it was
    /// produced, so it reads as one open field.
    pub(super) fn admit_fields(&self, aspect: SchemaAspectId) -> Result<(), Unproduced> {
        // A measured output may read its source fields, but no producer
        // can address the internal projection as an input.
        let input = self
            .schema
            .aspect(aspect)
            .ok()
            .filter(|a| a.group_slot().is_none());
        let (Some(read), Ok(output)) = (input, self.schema.aspect(self.output)) else {
            return Err(Unproduced::refused(
                "a derived output read an undeclared aspect",
            ));
        };
        let output = match output.policies() {
            [] => &[FieldPolicy::Open][..],
            fields => fields,
        };
        let dominated = read.policies().iter().all(|&p_in| {
            (output.iter()).all(|&p_out| FieldPolicy::fed([p_out, p_in]) == Some(p_out))
        });
        match dominated {
            true => Ok(()),
            false => Err(Unproduced::refused(
                "a derived output read a field its own field policies would disclose more widely",
            )),
        }
    }

    /// The disclosure scope of the subject, whose lineage gates its
    /// producer reads names through: its discloser, or itself outside
    /// every class.
    pub(crate) fn subject_scope(&mut self) -> Result<EntityId, Unproduced> {
        Ok(self.subject_discloser()?.unwrap_or(self.subject))
    }

    pub(super) fn subject_discloser(&mut self) -> Result<Discloser, Unproduced> {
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
        let classes = self.schema.classes();
        let Some(child) = classes.child(table) else {
            return Ok(classes.class_of(table).map(|_| entity));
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
