//! A serial budget's ledger lineage: how a child joins its parent's ledgers,
//! when two budgets share one lineage, and one admission step across it.
use std::sync::{Arc, MutexGuard};

use super::{MemoryLimitDenial, MemoryLimitLevel, SerialLedger, SerialMemoryBudget};

impl SerialMemoryBudget {
    /// Retain the child's own limit and draw every reservation from its parent.
    /// A parent whose every ledger the child already holds adds none, so the
    /// child's own lineage is shared rather than rebuilt.
    pub(crate) fn within_parent(&self, parent: &Self) -> Self {
        let held =
            |ledger: &Arc<SerialLedger>| self.ledgers.iter().any(|own| Arc::ptr_eq(own, ledger));
        if parent.ledgers.iter().all(held) {
            return self.clone();
        }
        let mut ledgers = self.ledgers.to_vec();
        for ledger in parent.ledgers.iter() {
            if !ledgers.iter().any(|own| Arc::ptr_eq(own, ledger)) {
                ledgers.push(Arc::clone(ledger));
            }
        }
        Self {
            ledgers: ledgers.into(),
        }
    }

    pub(in crate::authority) fn same_lineage(&self, other: &Self) -> bool {
        self.ledgers.len() == other.ledgers.len()
            && self
                .ledgers
                .iter()
                .zip(other.ledgers.iter())
                .all(|(a, b)| Arc::ptr_eq(a, b))
    }

    /// Moves a hold of `from` bytes to `to` on every ledger, or on none. Each
    /// ledger is checked innermost first against its own ceiling and counter.
    pub(in crate::authority) fn resize(&self, from: u64, to: u64) -> Result<(), MemoryLimitDenial> {
        if let [only] = &*self.ledgers {
            let mut charge = lock(only);
            admit(only, &charge, 0, from, to)?;
            *charge = *charge - from + to;
            return Ok(());
        }
        // Requests can share budgets across threads. Issue order keeps overlapping
        // lineages deadlock-free; refusal order remains innermost policy first.
        let mut charges: Vec<_> = self
            .lock_order()
            .into_iter()
            .map(|(index, ledger)| (index, lock(ledger)))
            .collect();
        for (ancestor, ledger) in self.ledgers.iter().enumerate() {
            let charge = charges
                .iter()
                .find(|(index, _)| *index == ancestor)
                .unwrap();
            admit(ledger, &charge.1, ancestor, from, to)?;
        }
        for (_, charge) in &mut charges {
            **charge = **charge - from + to;
        }
        Ok(())
    }

    pub(super) fn lock_order(&self) -> Vec<(usize, &Arc<SerialLedger>)> {
        let mut order: Vec<_> = self.ledgers.iter().enumerate().collect();
        order.sort_unstable_by(|(_, a), (_, b)| a.issue_order.cmp(&b.issue_order));
        order
    }
}

fn lock(ledger: &SerialLedger) -> MutexGuard<'_, u64> {
    ledger
        .charged
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Whether the ledger at `ancestor` admits moving a hold of `from` to `to`.
fn admit(
    ledger: &SerialLedger,
    charge: &u64,
    ancestor: usize,
    from: u64,
    to: u64,
) -> Result<(), MemoryLimitDenial> {
    let charged = *charge - from;
    let level = MemoryLimitLevel::Policy {
        ancestor: ancestor as u32,
    };
    if let Some(ceiling) = ledger.ceiling {
        let admitted = ceiling.saturating_sub(charged);
        if to > admitted {
            return Err(MemoryLimitDenial::refused(to, admitted, level));
        }
    }
    charged
        .checked_add(to)
        .ok_or_else(|| MemoryLimitDenial::overflow(to, charged, level))?;
    Ok(())
}
