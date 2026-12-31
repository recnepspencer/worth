//! What one run of a recipe read itself. What it asked of others stays one
//! edge each, however much those read.
use std::collections::BTreeSet;
use std::sync::Arc;

use worth_relational::{ReadView, RecordedRead};

use super::Pinned;
use crate::memo::stored::Input;
use crate::memo::{Recording, Witness};
use crate::Error;

#[derive(Default)]
// v2-guard: plain-data
pub struct Evidence {
    pub session: worth_relational::ReadSession,
    pub witnesses: BTreeSet<Witness>,
    witness_units: usize,
    deadline_units: usize,
    pub deadline_sources: BTreeSet<worth_relational::MemoDeadline>,
    /// Direct causal inputs, recorded only for a traced recipe.
    pub inputs: BTreeSet<Input>,
    pub recording: Recording,
    pub incomplete: bool,
}

impl Evidence {
    /// Charges what is recorded so far, or gives it up when it has no room.
    pub fn account(&mut self, pinned: &Pinned) {
        let total = self.session.units()
            + self.witness_units
            + self.deadline_units
            + Input::units(self.inputs.len());
        if !self.incomplete && !self.recording.resize(&pinned.core.memo, total) {
            *self = Self {
                incomplete: true,
                ..Self::default()
            };
        }
    }

    pub fn observe(&mut self, pinned: &Pinned, read: RecordedRead) {
        if pinned.records() && !self.incomplete {
            self.session.observe(read);
            self.account(pinned);
        }
    }

    pub fn input(&mut self, pinned: &Pinned, input: Input) {
        if pinned.records() && !self.incomplete && self.inputs.insert(input) {
            self.account(pinned);
        }
    }

    pub fn witness(&mut self, pinned: &Pinned, witness: Witness) {
        let units = witness.units();
        if !self.incomplete && self.witnesses.insert(witness) {
            self.witness_units += units;
            self.account(pinned);
        }
    }

    /// Takes the obligations the recipe's own views collected.
    pub fn absorb(&mut self, pinned: &Pinned, own: &[Arc<ReadView>]) -> Result<(), Error> {
        for view in own {
            if !self.incomplete {
                let sources = view.take_deadline_sources()?;
                if !sources.is_empty() {
                    for source in sources {
                        let units = source.units();
                        if self.deadline_sources.insert(source) {
                            self.deadline_units += units;
                        }
                    }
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
pub fn head_decides(view: &ReadView) -> bool {
    !view.at_head() && view.settles_rows()
}
