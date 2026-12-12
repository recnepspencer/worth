//! What the matrix exercised: every transition the simulator drives,
//! landed, and every refusal and crash class it judges. A model check
//! over a transition that never ran passes vacuously; the floors turn a
//! generator or schema change that starves one into a failure.

use std::collections::BTreeMap;

/// Every outcome the matrix must reach at least once.
const FLOORS: [&str; 26] = [
    "floor rollback and recovery",
    "commit",
    "MoveScope",
    "move vs edit",
    "move vs move",
    "cold scope twins",
    "fast-forward",
    "three-way merge",
    "up-to-date merge",
    "merge conflict refusal",
    "merge protection refusal",
    "undo",
    "sent effect undo refusal",
    "nothing to undo",
    "redo",
    "nothing to redo",
    "cherry-pick",
    "revert",
    "replay conflict refusal",
    "sent effect revert refusal",
    "gesture adopt",
    "gesture conflict refusal",
    "gesture cancel",
    "checkpoint",
    "power loss between steps",
    "crash under a step",
];

#[derive(Debug, Default)]
pub(super) struct Tally(BTreeMap<&'static str, u64>);

impl Tally {
    pub(super) fn note(&mut self, outcome: &'static str) {
        *self.0.entry(outcome).or_default() += 1;
    }

    pub(super) fn absorb(&mut self, seed: Self) {
        for (outcome, count) in seed.0 {
            *self.0.entry(outcome).or_default() += count;
        }
    }

    /// Asserts every floor; a replay of one seed (`WORTH_DST_SEED`) is not
    /// held to them.
    pub(super) fn floors(&self) {
        eprintln!("relational_home_dst coverage: {:?}", self.0);
        if std::env::var("WORTH_DST_SEED").is_ok() {
            return;
        }
        for outcome in FLOORS {
            assert!(
                self.0.get(outcome).is_some_and(|n| *n > 0),
                "coverage: the matrix never reached `{outcome}`: {:?}",
                self.0
            );
        }
    }
}
