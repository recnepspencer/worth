//! Keyed coupled edits and independent checks on their original receipts.
use super::super::{
    expected_head::{assert_original_receipt, head},
    outputs, publish,
    schema::ReadOutput,
    Producer, Program, INHERITING, OVERRIDING, SHARED,
};
use std::num::NonZeroUsize;
use worth_foundational::facade::RecordedCommitIdentity;
use worth_query_host::{
    facade::{
        application_entry::WorthQueryEditEnvelopeOutcome as Outcome,
        primary_graph::WorthQueryRecoveredApplicationCommitReceipt,
    },
    Session,
};

pub(super) struct Batch {
    key: u64,
    pub(super) values: [u64; 2],
    receipt: WorthQueryRecoveredApplicationCommitReceipt,
}

pub(super) fn commit(session: &Session<'_, Program>, next_key: &mut u64) -> Batch {
    let key = *next_key;
    *next_key += 1;
    let values = [10 + key, 100 + key];
    let Outcome::Committed(committed) = publish(
        session.batch(),
        key,
        (SHARED, Some(values[0])),
        Some(values[1]),
    ) else {
        panic!("fresh batch {key} must commit");
    };
    assert_eq!(outputs(session), values);
    let receipt = recovered(session, key, values);
    assert_original_receipt(&receipt, committed.receipt());
    Batch {
        key,
        values,
        receipt,
    }
}

fn recovered(
    session: &Session<'_, Program>,
    key: u64,
    [input, override_value]: [u64; 2],
) -> WorthQueryRecoveredApplicationCommitReceipt {
    let outcome = publish(
        session.batch(),
        key,
        (SHARED, Some(input)),
        Some(override_value),
    );
    let Outcome::RecoveredCommitted(receipt) = outcome else {
        panic!("batch {key} must replay: {outcome:?}");
    };
    receipt
}

impl Batch {
    pub(super) fn commit_identity(&self) -> RecordedCommitIdentity {
        self.receipt.new_product_head().selected_commit()
    }

    pub(super) fn assert_replay(&self, session: &Session<'_, Program>) {
        let before = head(session);
        let (receipt, work) = session.with_work_ledger().record(|session| {
            let receipt = recovered(session, self.key, self.values);
            let drift = publish(
                session.batch(),
                self.key,
                (SHARED, Some(self.values[0] + 1)),
                Some(self.values[1]),
            );
            assert!(
                matches!(drift, Outcome::IdempotencyIntentDrift),
                "{drift:?}"
            );
            receipt
        });
        assert_eq!(work.producer_evals::<Producer>(), 0);
        assert_eq!(receipt, self.receipt);
        let snapshot = session
            .snapshot_at_original_receipt(&receipt, NonZeroUsize::new(128).unwrap())
            .unwrap();
        assert_eq!(
            RecordedCommitIdentity::from(*snapshot.selected_commit()),
            self.receipt.new_product_head().selected_commit()
        );
        assert_eq!(
            [INHERITING, OVERRIDING].map(|owner| {
                let rows = snapshot.query(ReadOutput { owner }).unwrap();
                assert_eq!(rows.len(), 1);
                rows[0].value
            }),
            self.values
        );
        assert_eq!(head(session), before);
    }
}
