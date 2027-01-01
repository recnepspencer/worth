//! Lower observations to the physical stamps and gap reads of an attempt.
use super::Aspects;
use crate::{
    rows::settled_from, Error, FieldReader, FieldSelection, RecordedRead, RecordedReads, Tx,
};

impl FieldReader<'_> {
    /// Resolve a canonical point read on the draft. The directory stamp is
    /// recorded by disclosed_aspects even if no row is visible.
    pub fn observe_row(&mut self, read: &RecordedRead) -> Result<Option<Aspects>, Error> {
        let RecordedRead::Row {
            row,
            aspects: FieldSelection::Fields(fields),
        } = read
        else {
            return Err(Error::Schema("expected a projected row"));
        };
        let fields: Vec<_> = fields.iter().copied().collect();
        Ok(self.disclosed_aspects(*row, &fields)?.map(|allowed| {
            fields
                .into_iter()
                .zip(allowed)
                .filter_map(|(field, see)| see.then_some(field))
                .collect()
        }))
    }
}

impl Tx {
    /// A new ask changes an empty result too. Standing on an existing
    /// line also depends on every intervening revision (including ABA).
    pub fn observe_answers(&mut self, reads: &RecordedReads) -> Result<(), Error> {
        for read in reads.reads() {
            let RecordedRead::Witness {
                subject,
                table,
                selected,
            } = read
            else {
                return Err(Error::Schema("expected a witness lookup"));
            };
            let prefix = settled_from(*subject);
            self.rows.note_range_read(&prefix)?;
            self.rows.note_disclosure();
            if *selected {
                self.fence_parent();
            } else {
                // A placement or grant can disclose an existing posting
                // without changing the reverse index.
                let mut candidates = Vec::new();
                self.rows.base().scan(&prefix, |key, _| {
                    if key.item().table() == *table {
                        candidates.push(key.item());
                    }
                })?;
                self.field_reader()?.observe(&candidates, &[])?;
            }
        }
        Ok(())
    }
}
