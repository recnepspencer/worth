//! A clerk's live views of the bank: a dashboard of account balances
//! receives only the fields a commit moved, the derived credit beside the
//! balance it was derived from in the same commit; a regional liquidity
//! board moves an account between two regions alone; edits to customers
//! and notes neither view reads wake neither; and revoking the clerk's
//! rights on one bank drops its accounts and empties its region at once.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use worth_query_ops::OpsLiveGroupExt;

use worth_query_decl::lowering::Disclosed;
use worth_query_decl::{BoundedString, Counter};
use worth_query_host::{Aggregate, Frame, GrantTarget, GroupDelta, Pace, RowDelta};

use super::super::fixture::{text, Held, Seen};
use super::program::{
    act_teller, member, open_account, open_hub, Account, Accounts, BankOp, Dashboard, CLERK, SOUTH,
    TELLER,
};

fn counted(count: &Arc<AtomicU64>) -> impl Fn() + Send + Sync + 'static {
    let count = count.clone();
    move || {
        count.fetch_add(1, Ordering::SeqCst);
    }
}

fn liquidity(balances: &[i64]) -> Aggregate {
    Aggregate {
        count: balances.len() as u64,
        sum: balances.iter().sum(),
        min: balances.iter().min().copied(),
        max: balances.iter().max().copied(),
    }
}

fn region(name: &str) -> BoundedString<8> {
    text(name)
}

#[test]
fn a_clerks_dashboard_and_liquidity_board_follow_the_bank_live() {
    let home = super::program::home();
    let teller = member(&home, "teller", TELLER);
    let clerk = member(&home, "clerk", CLERK);
    let hub = open_hub(&teller);
    let first = open_account(&teller, super::program::NORTH, hub, "n1").account;
    for label in ["n2", "n3", "n4", "n5", "n6"] {
        open_account(&teller, super::program::NORTH, hub, label);
    }
    let south = open_account(&teller, SOUTH, hub, "s1").account;
    act_teller(
        &teller,
        [BankOp::SetAccountRegion {
            account: south,
            region: region("south"),
        }],
    )
    .unwrap();

    let mut dashboard = Held::new(clerk.live(Dashboard, Pace::immediate()).unwrap());
    let accounts = clerk.live(Accounts, Pace::immediate()).unwrap();
    let mut board = accounts.grouped(Account::REGION, Account::BALANCE);
    let wakes = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
    dashboard.on_dirty(counted(&wakes.0)).unwrap();
    board.live().on_dirty(counted(&wakes.1)).unwrap();
    assert_eq!(dashboard.poll(), Seen::Rows(7));
    let Frame::Reset(mut regions) = board.poll().unwrap() else {
        panic!("the board opens whole")
    };
    assert_eq!(regions[&region("north")], liquidity(&[100; 6]));

    // A deposit moves the balance and the credit derived from it, together.
    act_teller(
        &teller,
        [BankOp::AddAccountBalance {
            account: first,
            delta: 50,
        }],
    )
    .unwrap();
    let mut live = clerk.live(Dashboard, Pace::immediate()).unwrap();
    assert!(matches!(live.poll().unwrap(), Frame::Reset(_)));
    act_teller(
        &teller,
        [BankOp::AddAccountBalance {
            account: first,
            delta: 25,
        }],
    )
    .unwrap();
    let Frame::Delta(deltas) = live.poll().unwrap() else {
        panic!("a deposit is a delta")
    };
    let [RowDelta::Update { fields, .. }] = &deltas[..] else {
        panic!("one account moved: {} deltas", deltas.len())
    };
    assert_eq!(fields.len(), 2, "the balance and its derived credit");
    assert_eq!(
        fields.get(Account::BALANCE).unwrap(),
        Some(Disclosed::Present(Counter::new(175)))
    );
    assert_eq!(
        fields.get(Account::AVAILABLE_CREDIT).unwrap(),
        Some(Disclosed::Present(325))
    );
    assert_eq!(dashboard.poll(), Seen::Rows(7));
    apply(&mut regions, board.poll().unwrap());
    assert_eq!(
        regions[&region("north")],
        liquidity(&[175, 100, 100, 100, 100, 100])
    );

    // Moving an account between regions tells those two regions alone.
    act_teller(
        &teller,
        [BankOp::SetAccountRegion {
            account: first,
            region: region("east"),
        }],
    )
    .unwrap();
    let frame = board.poll().unwrap();
    let Frame::Delta(changes) = &frame else {
        panic!("a move is a delta")
    };
    assert_eq!(changes.len(), 2, "east and north: {changes:?}");
    apply(&mut regions, frame);
    let stats = board.stats();
    assert_eq!(
        (stats.last_rows_touched, stats.last_buckets_touched),
        (1, 2)
    );
    assert!(!stats.used_bulk_rebuild);
    assert_eq!(regions[&region("east")], liquidity(&[175]));
    assert_eq!(regions[&region("north")], liquidity(&[100; 5]));
    dashboard.poll();

    // Customers and notes are read by neither view.
    let before = (
        wakes.0.load(Ordering::SeqCst),
        wakes.1.load(Ordering::SeqCst),
    );
    act_teller(
        &teller,
        [
            BankOp::InScope {
                scope: super::program::NORTH,
            },
            BankOp::InsertCustomer {
                name: text("walk-in"),
            },
            BankOp::SetAccountNote {
                account: first,
                note: Some(text("called")),
            },
        ],
    )
    .unwrap();
    let after = (
        wakes.0.load(Ordering::SeqCst),
        wakes.1.load(Ordering::SeqCst),
    );
    assert_eq!(after, before, "no view woke");
    assert_eq!(
        (dashboard.poll(), board.poll().unwrap()),
        (Seen::Quiet, Frame::Quiet)
    );

    // Revoking the clerk's rights on the southern bank drops its account
    // from the dashboard and empties its region, at once.
    let grant = worth_query_host::grant_named(format!("clerk@{}", SOUTH.get()).as_bytes());
    home.govern(|tx| tx.revoke(GrantTarget::Scope(SOUTH), grant))
        .unwrap();
    assert_eq!(wakes.1.load(Ordering::SeqCst), after.1 + 1, "woken at once");
    assert_eq!(dashboard.poll(), Seen::Rows(6));
    let frame = board.poll().unwrap();
    assert_eq!(
        frame,
        Frame::Delta(vec![GroupDelta::Remove {
            key: region("south")
        }])
    );
    apply(&mut regions, frame);
    assert_eq!(
        regions.keys().cloned().collect::<Vec<_>>(),
        [region("east"), region("north")]
    );
}

/// Applies a grouped frame to the regions a consumer holds.
fn apply(
    regions: &mut BTreeMap<BoundedString<8>, Aggregate>,
    frame: Frame<BTreeMap<BoundedString<8>, Aggregate>, Vec<GroupDelta<BoundedString<8>>>>,
) {
    match frame {
        Frame::Reset(whole) => *regions = whole,
        Frame::Delta(changes) => {
            for change in changes {
                match change {
                    GroupDelta::Upsert { key, aggregate } => {
                        regions.insert(key, aggregate);
                    }
                    GroupDelta::Remove { key } => {
                        regions.remove(&key);
                    }
                }
            }
        }
        Frame::Pending { .. } | Frame::Quiet => {}
    }
}
