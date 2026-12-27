//! The invariants an impact names: static declarations over the subject and
//! the outputs its reader was shown, never a hidden one.
use std::collections::BTreeSet;

use worth_id::{SchemaAspectId, TableId};

use super::ReadView;

impl ReadView {
    pub(super) fn invariant_names<F: Ord>(
        &self,
        touched: &BTreeSet<(TableId, F)>,
        project: &dyn Fn(TableId, SchemaAspectId) -> Option<F>,
    ) -> Vec<&'static str> {
        let mut names = Vec::new();
        for rule in self.schema.invariants() {
            let reads = |table, aspects: &[SchemaAspectId]| {
                aspects
                    .iter()
                    .any(|a| project(table, *a).is_some_and(|id| touched.contains(&(table, id))))
            };
            let changes = matches!(&rule.input, crate::schema::InvariantInput::Changes { inputs, .. }
                if inputs.watched.iter().chain(&inputs.reads).any(|(table, fields)| reads(*table, fields)));
            if changes
                || reads(rule.table, &rule.reads)
                || rule
                    .follows
                    .iter()
                    .any(|f| f.table().is_some_and(|table| reads(table, &f.reads)))
            {
                names.push(rule.name());
            }
        }
        names.sort_unstable();
        names.dedup();
        names
    }
}
