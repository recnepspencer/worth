//! An open transaction tap reports every settled host call by its declared
//! identity, structural codes and the work it alone caused, and never by a
//! refusal message or an input.
use worth_query_decl::facade::application_program::ApplicationNoOutputGraph;
use worth_query_host::facade::declaration::application_schema::ApplicationOperationMarkerIdentity;
use worth_query_host::facade::diagnostics::{
    TransactionEvent, TransactionKind as Kind, TransactionOutcome as Outcome, TransactionTapConfig,
    TransactionTapGuard,
};
use worth_query_host::facade::WorthQueryRefusalCategory as Category;

use super::handler::CLASSIFIED;
use super::invariant::NonNegativeStock;
use super::reviewing::{approve, digest, head, propose, proposed, retitle};
use super::*;

const EDIT_STOCK: &str =
    <EditStockOp as ApplicationOperationMarkerIdentity<StockSchema>>::IDENTIFIER;
const NON_NEGATIVE: &str = "branch-merge-non-negative-stock";

impl Stockroom {
    fn tap(&self, capacity: usize) -> TransactionTapGuard {
        let config = TransactionTapConfig::bounded(capacity).expect("a capacity in range");
        let diagnostics = self.home.diagnostics();
        diagnostics
            .subscribe_transactions(config, || {})
            .expect("the tap opens")
    }

    fn active_taps(&self) -> usize {
        self.home.diagnostics().active_transaction_taps()
    }
}

fn editing(sku: &str, key: u64, edit: Edit) -> EditStock {
    EditStock {
        sku: sku.to_owned(),
        by: key,
        edit,
    }
}

fn drained(tap: &TransactionTapGuard) -> Vec<TransactionEvent> {
    tap.drain_since(0).events
}

fn assert_committed(event: &TransactionEvent, kind: Kind, operation: &str) {
    assert_eq!(event.kind, kind, "{event:?}");
    assert_eq!(event.operation_id, operation, "{event:?}");
    assert!(
        matches!(event.outcome, Outcome::Committed { revision: Some(_) }),
        "{event:?}"
    );
}

#[test]
fn every_host_funnel_reports_one_ordered_event_without_a_work_ledger_wrapper() {
    in_memory(|room| {
        let tap = room.tap(64);
        let session = room.session();
        session
            .run(editing("bolt", 1, Edit::Receive(5)))
            .expect("a run commits");
        let keyed = editing("bolt", 2, Edit::Receive(5));
        session
            .run_with_key(keyed, &2_u64)
            .expect("a keyed run commits");
        let batch = |key: u64, edit: Edit| {
            session.batch().runtime_stages(key, |stages| {
                stages.push_stage::<ApplicationNoOutputGraph, _>(editing("nut", key, edit));
            })
        };
        batch(3, Edit::Receive(1)).expect("the batch settles");
        batch(4, Edit::Retitle(String::new())).expect("the refused batch settles");
        let owned = session.clone().into_owned();
        owned
            .try_with_session(|call| call.run(editing("nut", 5, Edit::Receive(2))))
            .expect("the owned session commits");
        let created = room.cut(room.main(), "tapped");

        let events = drained(&tap);
        let seqs: Vec<u64> = events.iter().map(|event| event.seq).collect();
        assert_eq!(seqs, (1..=6).collect::<Vec<_>>(), "{events:#?}");
        for action in [&events[0], &events[1], &events[4]] {
            assert_committed(action, Kind::Action, EDIT_STOCK);
            assert!(action.changed_record_count > 0, "{action:?}");
            assert!(action
                .work_ledger
                .invariant_evals
                .contains_key(NON_NEGATIVE));
            assert_eq!(action.branch_name, "primary");
        }
        assert_committed(&events[2], Kind::Batch, "edit_envelope");
        assert_eq!(events[3].kind, Kind::Batch);
        match &events[3].outcome {
            Outcome::Refused {
                report_code,
                category,
                domain_refusal_code,
            } => {
                assert_eq!(report_code, "query.edit.stage.domain");
                assert_eq!(*category, Some(Category::Validation));
                assert_eq!(
                    domain_refusal_code.as_deref(),
                    Some("stockroom.title.empty")
                );
            }
            other => panic!("the empty title refuses: {other:?}"),
        }
        let branched = &events[5];
        assert_committed(branched, Kind::BranchOperation, "create_branch");
        assert_eq!(branched.branch_name, "tapped");
        assert_eq!(room.branch("tapped"), created);
    });
}

#[test]
fn a_refusal_event_names_codes_and_never_the_refusal_message_or_input() {
    in_memory(|room| {
        let tap = room.tap(8);
        let session = room.session();
        let secret = format!("{CLASSIFIED}201");
        session
            .run(editing("bolt", 1, Edit::Retitle(secret.clone())))
            .expect_err("the classified title refuses");
        session
            .run(editing("bolt", 2, Edit::Receive(-1_000)))
            .expect_err("the stock cannot go negative");

        let events = drained(&tap);
        assert_eq!(events.len(), 2, "{events:#?}");
        let classified = Outcome::Refused {
            report_code: "query.host.session.run".to_owned(),
            category: Some(Category::Validation),
            domain_refusal_code: Some("stockroom.title.classified".to_owned()),
        };
        assert_eq!(events[0].outcome, classified);
        let shown = format!("{events:?}");
        for leaked in [secret.as_str(), "Secret", "denied", "no such stock"] {
            assert!(!shown.contains(leaked), "{leaked} leaked: {shown}");
        }
        match &events[1].outcome {
            Outcome::Refused {
                domain_refusal_code,
                ..
            } => {
                assert_eq!(domain_refusal_code.as_deref(), Some("stock.negative"));
            }
            other => panic!("the invariant refuses: {other:?}"),
        }
        assert!(events.iter().all(|event| event.changed_record_count == 0));
    });
}

#[test]
fn each_event_counts_only_its_own_work_on_a_shared_ledger() {
    in_memory(|room| {
        let tap = room.tap(8);
        let session = room.session();
        let ((), ledger) = session.with_work_ledger().record(|counted| {
            counted
                .run(editing("bolt", 1, Edit::Receive(1)))
                .expect("the first run commits");
            counted
                .run(editing("nut", 2, Edit::Receive(1)))
                .expect("the second run commits");
        });
        let events = drained(&tap);
        assert_eq!(events.len(), 2, "{events:#?}");
        let first = events[0].work_ledger.invariant_evals[NON_NEGATIVE];
        let second = events[1].work_ledger.invariant_evals[NON_NEGATIVE];
        assert!(first > 0 && second > 0, "{events:#?}");
        assert_eq!(first + second, ledger.invariant_evals::<NonNegativeStock>());
    });
}

#[test]
fn a_detached_home_counts_no_tap_and_reports_nothing_while_no_tap_is_open() {
    in_memory(|room| {
        assert_eq!(room.active_taps(), 0);
        room.edit(room.main(), "bolt", Edit::Receive(1));
        let tap = room.tap(4);
        let second = room.tap(4);
        assert_eq!(room.active_taps(), 2);
        drop(second);
        room.edit(room.main(), "bolt", Edit::Receive(1));
        assert_eq!(drained(&tap).len(), 1, "only the call made while open");
        drop(tap);
        assert_eq!(room.active_taps(), 0);
        room.edit(room.main(), "bolt", Edit::Receive(1));
        room.cut(room.main(), "detached");
        let reopened = room.tap(4).drain_since(0);
        assert!(reopened.events.is_empty(), "{reopened:?}");
        assert_eq!(
            reopened.latest_seq, 0,
            "nothing was reported while detached"
        );
    });
}

#[test]
fn an_approved_review_and_its_export_each_report_one_committed_branch_operation() {
    in_memory(|room| {
        let main = room.main();
        let side = room.cut(main, "reviewed");
        room.edit(side, "bolt", retitle("reviewed bolt"));
        let proposal = proposed(propose(&room, main, side, "tapped-review"));
        let tap = room.tap(16);
        let session = room.session();
        (session.branches())
            .export_review_archive(proposal.id())
            .expect("the review exports");
        let reviewed = digest(&room, &proposal);
        approve(&room, &proposal, reviewed, head(&room, main), "tapped-approve")
            .expect("the reviewed merge settles");

        let events = drained(&tap);
        let reported = |operation: &str| -> Vec<&TransactionEvent> {
            let named = events.iter().filter(|event| event.operation_id == operation);
            named.collect()
        };
        let exported = reported("export_review_archive");
        assert_eq!(exported.len(), 1, "{events:#?}");
        assert_eq!(exported[0].kind, Kind::BranchOperation);
        assert_eq!(exported[0].outcome, Outcome::Committed { revision: None });
        let approved = reported("approve_merge");
        assert_eq!(approved.len(), 1, "{events:#?}");
        assert_committed(approved[0], Kind::BranchOperation, "approve_merge");
    });
}
