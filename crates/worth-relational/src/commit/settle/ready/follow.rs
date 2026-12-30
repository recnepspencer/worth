//! Carries what a publication settled, woke, moved or removed from the
//! settling graph into the ready set.
use super::super::Stages;
use super::OrderedReady;
use crate::derived::wave::Visible;
use crate::rows::{source_record, RowChange};
use crate::schema::{decl_numbers, Schema};
use crate::Error;

impl Stages<'_> {
    pub(in crate::commit::settle) fn reseed(
        &mut self,
        ready: &mut OrderedReady,
        schema: &Schema,
        preview: Option<&Visible<'_>>,
    ) -> Result<(), Error> {
        self.ready_entered.clear();
        self.moved.clear();
        self.state.departed.clear();
        ready.seed(&self.state, schema, &self.materialized.1, preview)
    }

    pub(in crate::commit::settle) fn ingest_ready(
        &mut self,
        ready: &mut OrderedReady,
        schema: &Schema,
        preview: Option<&Visible<'_>>,
    ) -> Result<(), Error> {
        if std::mem::take(&mut self.reseeded) {
            return self.reseed(ready, schema, preview);
        }
        let departed = std::mem::take(&mut self.state.departed);
        ready.release(&self.state, &departed, &mut self.ready_entered);
        ready.leave(&self.state, &departed);
        let mut fresh = std::mem::take(&mut self.ready_entered);
        // An emitted row handed to another root takes its rank from there.
        for id in std::mem::take(&mut self.moved) {
            for (number, decl) in decl_numbers(schema.derived()) {
                if schema.derived_table(decl)? == id.table() {
                    let known = fresh.len();
                    self.state.nodes_of_entity(number, id, &mut fresh);
                    ready.remove(fresh.iter().skip(known).copied());
                }
            }
        }
        if !fresh.is_empty() {
            ready.ingest(&self.state, schema, &self.materialized.1, preview, fresh)?;
        }
        Ok(())
    }

    /// Notes the emitted rows whose provenance `outputs` replace.
    pub(in crate::commit::settle) fn note_moved(&mut self, outputs: &[RowChange]) {
        let moved = outputs.iter().filter(|edit| {
            let id = edit.key.entity();
            edit.key == source_record(id) && edit.before.is_some() && edit.after.is_some()
        });
        self.moved.extend(moved.map(|edit| edit.key.entity()));
    }
}
