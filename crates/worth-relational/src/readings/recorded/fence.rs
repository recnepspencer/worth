//! Lower observations to the physical stamps and gap reads of an attempt.
use super::Aspects;
use crate::{Error, FieldReader, FieldSelection, RecordedRead};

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
