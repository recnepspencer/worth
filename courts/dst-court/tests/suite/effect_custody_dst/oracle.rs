//! What must hold between the home's ledger and the provider's own
//! record, whatever was interrupted on the way.

use std::collections::BTreeMap;

use dst_court::Trace;
use worth_relational::{EffectDisposition, EffectRecord, EffectState, IdempotencyKey, MAIN};

use super::provider::Operation;
use super::world::World;

/// What earlier checks saw that no later step may take back.
#[derive(Default)]
pub(super) struct Ledger {
    finished: BTreeMap<u64, EffectState>,
}

/// Why the ledger may not contact the provider about this row's key.
fn bar(row: &EffectRecord) -> Option<&'static str> {
    match (row.state(), row.disposition()) {
        (_, EffectDisposition::Contradictory) => Some("its evidence is contradictory"),
        (EffectState::Completed, _) => Some("it completed"),
        (EffectState::Failed, _) => Some("it was rejected"),
        (_, EffectDisposition::SendsExhausted) => Some("its sends are exhausted"),
        _ => None,
    }
}

impl World {
    /// Checked after every step.
    pub(super) fn check(&mut self, trace: &mut Trace) {
        let rows = self.rows();
        for row in &rows {
            let key = self.key(row);
            let operation = self.network.operation(&key);
            check_row(row, &operation);
            if let Some(reason) = bar(row) {
                if operation.barred.is_none() {
                    trace.note(format_args!("operation {}: {reason}", key.operation));
                    self.tally.note(reason);
                }
                self.network.bar(key, reason);
            }
        }
        for (id, state) in &self.ledger.finished {
            let row = rows.iter().find(|row| row.id() == *id);
            assert_eq!(
                row.map(EffectRecord::state),
                Some(*state),
                "effect {id} was already finished"
            );
        }
        self.ledger.finished.extend(
            rows.iter()
                .filter(|row| matches!(row.state(), EffectState::Completed | EffectState::Failed))
                .map(|row| (row.id(), row.state())),
        );
        for (key, operation) in self.network.operations() {
            assert!(
                operation.lied || operation.executed.len() <= 1,
                "operation {} executed as generations {:?} at an honest provider",
                key.operation,
                operation.executed
            );
        }
    }

    /// Checked once the network has healed and every deadline passed.
    pub(super) fn check_settled(&mut self, trace: &mut Trace) {
        self.check(trace);
        let mut keys: BTreeMap<IdempotencyKey, Vec<EffectRecord>> = BTreeMap::new();
        for row in self.rows() {
            keys.entry(self.key(&row)).or_default().push(row);
        }
        for (key, rows) in keys {
            let operation = self.network.operation(&key);
            let parked = rows.iter().any(|row| row.disposition().parked());
            let wanted = rows
                .iter()
                .any(|row| row.origin() == MAIN && row.state() != EffectState::Cancelled);
            if !parked && wanted {
                assert!(
                    operation.rejected || !operation.executed.is_empty(),
                    "operation {} was never carried out: {rows:?}",
                    key.operation
                );
            }
            if !wanted && !operation.lied {
                assert!(
                    operation.executed.is_empty(),
                    "operation {} executed after every request for it was withdrawn: {rows:?}",
                    key.operation
                );
            }
        }
    }
}

fn check_row(row: &EffectRecord, operation: &Operation) {
    if row.generation() > 0 {
        assert_eq!(row.origin(), MAIN, "a preview sent an effect: {row:?}");
    }
    let executed = operation.executed.len();
    match row.state() {
        EffectState::Completed => assert!(executed > 0, "completed without an execution: {row:?}"),
        EffectState::Failed => assert!(operation.rejected, "failed without a refusal: {row:?}"),
        EffectState::Cancelled if !operation.lied => assert!(
            operation
                .executed
                .iter()
                .all(|generation| *generation > row.generation())
                && operation.closed >= row.generation(),
            "effect {} was withdrawn while a send of it could execute",
            row.id()
        ),
        _ => {}
    }
}
