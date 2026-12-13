//! How often a matrix reached each situation it was written for.

use std::collections::BTreeMap;

/// The number of times each named situation was reached.
#[derive(Debug, Default)]
pub(super) struct Coverage(BTreeMap<&'static str, u64>);

impl Coverage {
    pub(super) fn note(&mut self, reached: &'static str) {
        *self.0.entry(reached).or_default() += 1;
    }

    pub(super) fn absorb(&mut self, other: Self) {
        for (reached, count) in other.0 {
            *self.0.entry(reached).or_default() += count;
        }
    }

    pub(super) fn reached(&self, situation: &str) -> bool {
        self.0.contains_key(situation)
    }

    /// Fails unless every one of `floors` was reached. A replay of one seed
    /// is not held to them.
    pub(super) fn covers(&self, floors: &[&str]) {
        eprintln!("coverage: {:?}", self.0);
        if std::env::var("WORTH_DST_SEED").is_ok() {
            return;
        }
        for situation in floors {
            assert!(
                self.reached(situation),
                "the matrix never reached `{situation}`: {:?}",
                self.0
            );
        }
    }
}
