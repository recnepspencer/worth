//! How far each reader's answers were last checked, so a read of a stored
//! answer walks only what landed since. Losing one costs a full walk. The
//! line itself decides whether a prefix applies, and none is ever shown.

use std::collections::BTreeMap;

use worth_relational::{CheckedPrefix, LineKey};

use super::{MemoStore, Recording, Reservation};

struct Kept {
    prefix: CheckedPrefix,
    used: u64,
    _charge: Reservation,
}

#[derive(Default)]
pub(super) struct Checked {
    lines: BTreeMap<LineKey, Kept>,
    by_use: BTreeMap<u64, LineKey>,
}

impl Checked {
    /// The entries' places it holds.
    pub(super) fn held(&self) -> usize {
        self.lines.len()
    }

    /// When the one used least recently was used.
    pub(super) fn oldest(&self) -> Option<u64> {
        self.by_use.first_key_value().map(|(&used, _)| used)
    }

    /// Lets go of the oldest, unless the oldest `resident` was used before it.
    pub(super) fn evict(&mut self, resident: Option<u64>) -> bool {
        let Some(first) = self.by_use.first_entry() else {
            return false;
        };
        if resident.is_some_and(|resident| resident < *first.key()) {
            return false;
        }
        self.lines.remove(&first.remove());
        true
    }
}

impl MemoStore {
    pub(crate) fn checked(&self, line: &LineKey) -> Option<CheckedPrefix> {
        self.checked.lines.get(line).map(|kept| kept.prefix)
    }

    /// Keeps what a finished walk checked, in place of what an earlier one
    /// did, for one entry of the budget.
    pub(crate) fn keep_checked(&mut self, prefix: CheckedPrefix) {
        let (line, used) = (prefix.line(), self.touch());
        if let Some(kept) = self.checked.lines.get_mut(&line) {
            self.checked.by_use.remove(&kept.used);
            (kept.prefix, kept.used) = (prefix, used);
        } else {
            let bytes = size_of::<(LineKey, Kept)>();
            let Some(charge) = self.reserve((0, bytes), true, &mut Recording::default()) else {
                self.not_admitted();
                return;
            };
            let kept = Kept {
                prefix,
                used,
                _charge: charge,
            };
            self.checked.lines.insert(line, kept);
        }
        self.checked.by_use.insert(used, line);
    }
}
