//! What one run of a recipe read itself. What it asked of others stays one
//! edge each, however much those read.
use std::collections::BTreeSet;
use std::sync::Arc;

use worth_id::EntityId;
use worth_relational::{ReadView, RecordedRead};

use crate::home::Pinned;
use crate::memo::stored::Input;
use crate::memo::{Recording, Witness};
use crate::Error;

#[derive(Default)]
pub(crate) struct Evidence {
    pub(crate) session: worth_relational::ReadSession,
    pub(crate) witnesses: BTreeSet<Witness>,
    witness_units: usize,
    pub(crate) deadline_rows: BTreeSet<EntityId>,
    /// Direct causal inputs, recorded only for a traced recipe.
    pub(crate) inputs: BTreeSet<Input>,
    pub(crate) recording: Recording,
    pub(crate) incomplete: bool,
}

impl Evidence {
    /// Charges what is recorded so far, or gives it up when it has no room.
    pub(crate) fn account(&mut self, pinned: &Pinned) {
        let total = self.session.units()
            + self.witness_units
            + self.deadline_rows.len()
            + Input::units(self.inputs.len());
        if !self.incomplete && !self.recording.resize(&pinned.core.memo, total) {
            *self = Self {
                incomplete: true,
                ..Self::default()
            };
        }
    }

    pub(crate) fn observe(&mut self, pinned: &Pinned, read: RecordedRead) {
        if pinned.records() && !self.incomplete {
            self.session.observe(read);
            self.account(pinned);
        }
    }

    pub(crate) fn input(&mut self, pinned: &Pinned, input: Input) {
        if pinned.records() && !self.incomplete && self.inputs.insert(input) {
            self.account(pinned);
        }
    }

    pub(crate) fn witness(&mut self, pinned: &Pinned, witness: Witness) {
        let units = witness.units();
        if !self.incomplete && self.witnesses.insert(witness) {
            self.witness_units += units;
            self.account(pinned);
        }
    }

    /// Takes the obligations the recipe's own views collected.
    pub(crate) fn absorb(&mut self, pinned: &Pinned, own: &[Arc<ReadView>]) -> Result<(), Error> {
        for view in own {
            if !self.incomplete {
                let rows = view.take_deadline_rows()?;
                if !rows.is_empty() {
                    self.deadline_rows.extend(rows);
                    self.account(pinned);
                }
            }
            for (entity, scope, needed) in view.witnesses_read() {
                let needed = needed.stored();
                self.witness(
                    pinned,
                    Witness {
                        entity,
                        scope,
                        needed,
                    },
                );
            }
        }
        Ok(())
    }
}

/// Whether a head other than the commit `view` reads decides which settled
/// rows it shows: it may show others under the next.
pub(crate) fn head_decides(view: &ReadView) -> bool {
    !view.at_head() && view.settles_rows()
}
