//! A read resumes its line where that reader last finished one. Only the
//! work may show it: every verdict is the one a full walk gives.
use super::super::fixture::budget;
use super::*;
use crate::suite::one_job::AskOnce;
use worth_query_host::SnapshotRead;
use worth_query_open::{ExecutionProfile, MemoBudget};
use worth_query_ops::CancellationSource;
use worth_query_ops::PinnedSnapshotOpsExt;

const EDITS: u64 = 32;
const HIDDEN: worth_query_decl::ScopeKey = EDITED_ELSEWHERE[0];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Seen {
    Absent,
    Current(u64),
    Retired,
}

/// The verdict on `row` at the head, with the units its walk was charged.
fn read(s: &Session<Bank>, row: Row) -> (Seen, u64) {
    s.pin()
        .unwrap()
        .compute_job(
            budget(1_000_000, 1 << 24),
            CancellationSource::new().token(),
        )
        .unwrap()
        .run(|ctx| {
            let seen = match ctx.standing(row)? {
                None => Seen::Absent,
                Some(Standing::Current { value: price, .. }) => Seen::Current(price),
                Some(Standing::Retired { .. }) => Seen::Retired,
                Some(_) => panic!("neither open nor expired"),
            };
            Ok((seen, ctx.work().ledger().work_units()))
        })
        .unwrap()
        .0
}

fn note(s: &Session<Bank>, lot: Lot, notes: std::ops::Range<u64>) {
    for note in notes {
        edit(s, vec![BankOp::SetNote { lot, note }]);
    }
}

/// Keeps one memo entry, so whatever is kept next evicts it.
fn cramped(disk: &RamDisk) -> (Home<Bank>, Session<Bank>, Lot) {
    let one = MemoBudget::entries(std::num::NonZeroUsize::MIN);
    world_with(disk, config_at(clock()).memo_budget(one))
}

#[test]
fn a_read_walks_only_what_landed_since_the_last_one() {
    let (_home, s, lot) = world(&RamDisk::new());
    let row = ask(&s, lot);
    note(&s, lot, 1..EDITS + 1);
    let (seen, cold) = read(&s, row);
    assert_eq!(seen, Seen::Current(14));
    assert!(cold > EDITS, "{cold}");
    assert_eq!(read(&s, row), (Seen::Current(14), 1));
    note(&s, lot, 100..101);
    let (seen, after_one) = read(&s, row);
    assert_eq!(seen, Seen::Current(14));
    assert!(after_one < cold / 4, "{after_one} of {cold}");
    edit(&s, vec![BankOp::SetSize { lot, size: 9 }]);
    assert_eq!(read(&s, row).0, Seen::Retired);
    edit(&s, vec![BankOp::SetSize { lot, size: 7 }]);
    assert_eq!(read(&s, row).0, Seen::Retired);
    assert_eq!(read(&s, row), (Seen::Retired, 1));
}

#[test]
fn an_evicted_prefix_costs_a_full_walk_and_changes_no_verdict() {
    let (_home, s, lot) = cramped(&RamDisk::new());
    let row = ask(&s, lot);
    let other = ask(&s, lot);
    note(&s, lot, 1..EDITS + 1);
    let cold = read(&s, row);
    assert!(cold.1 > EDITS);
    assert_eq!(read(&s, row), (Seen::Current(14), 1));
    read(&s, other);
    assert_eq!(read(&s, row), cold);
    assert_eq!(read(&s, row), (Seen::Current(14), 1));
}

#[test]
fn relying_on_an_answer_reuses_what_reading_it_checked() {
    let units = budget(EDITS, 1 << 24);
    let config = config_at(clock()).execution(ExecutionProfile {
        merge_reviews: units,
        ..ExecutionProfile::default()
    });
    let (_home, s, lot) = world_with(&RamDisk::new(), config);
    let (read_back, unread) = (ask(&s, lot), ask(&s, lot));
    // The whole line is longer than one review may walk.
    for batch in 0..4 {
        note(&s, lot, batch * 8 + 1..batch * 8 + 9);
        current(&s.pin().unwrap(), read_back);
    }
    edit(
        &s,
        vec![
            BankOp::RelyOnAppraisal {
                row: read_back,
                expect: Some(14),
                set_note_to_price: None,
            },
            BankOp::SetNote { lot, note: 0 },
        ],
    );
    let refused = s.act(Run::fresh(Edit {
        ops: worth_query_decl::BoundedVec::new(vec![BankOp::RelyOnAppraisal {
            row: unread,
            expect: None,
            set_note_to_price: None,
        }])
        .unwrap(),
    }));
    assert_eq!(
        refused.err().and_then(|error| error.interruption()),
        Some(worth_query_host::Interruption::BudgetExceeded)
    );
}

#[test]
fn one_readers_prefix_serves_no_other_reader_and_no_other_authority() {
    let (home, s, lot) = world(&RamDisk::new());
    let row = ask(&s, lot);
    let peer = home.session(principal(&home, "peer", OWNER)).unwrap();
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    note(&s, lot, 1..EDITS + 1);
    let cold = read(&s, row);
    assert_eq!(read(&s, row).1, 1);
    // What the owner checked neither discloses the answer nor shortens a walk.
    assert_eq!(read(&viewer, row), (Seen::Absent, 0));
    assert_eq!(read(&peer, row), cold);
    assert_eq!(read(&peer, row).1, 1);
    let more = ("more", peer.principal());
    grant(&home, more, OWNER, GrantTarget::Scope(HIDDEN));
    assert_eq!(read(&peer, row), cold);
    for name in ["peer", "more"] {
        let scope = if name == "peer" { SCOPE } else { HIDDEN };
        let id = worth_query_host::grant_named(name.as_bytes());
        home.govern(|tx| tx.revoke(GrantTarget::Scope(scope), id))
            .unwrap();
    }
    assert_eq!(read(&peer, row), (Seen::Absent, 0));
    assert_eq!(read(&s, row).1, 1);
}

/// The verdicts read after the steps in `reads`. A filing hidden from the
/// asker comes into sight and is hidden again. The office it names then
/// leaves, which moves no placement but has the older commits judged where
/// they stood.
fn hidden_again(reads: &[usize]) -> Vec<Seen> {
    let (home, s, lot) = world(&RamDisk::new());
    let clerk = home.session(principal(&home, "clerk", OWNER)).unwrap();
    let hidden = ("clerk hidden", clerk.principal());
    grant(&home, hidden, OWNER, GrantTarget::Scope(HIDDEN));
    let office = edit(&clerk, vec![BankOp::InsertOffice { number: 1 }]).offices[0];
    clerk
        .act(Run::fresh(InsertFilingWitnessed { office, number: 1 }))
        .and_then(Acted::executed)
        .unwrap();
    edit(
        &clerk,
        vec![BankOp::MoveOfficeScope {
            office,
            scope: HIDDEN.get(),
        }],
    );
    let row = edit_lot(&s, lot, vec![BankOp::RequestSearch { lot }]).searches[0];
    let mut seen = Vec::new();
    for step in 0..4 {
        match step {
            0 => {}
            1 => {
                edit(
                    &clerk,
                    vec![BankOp::MoveOfficeScope {
                        office,
                        scope: SCOPE.get(),
                    }],
                );
            }
            2 => {
                edit(
                    &clerk,
                    vec![BankOp::MoveOfficeScope {
                        office,
                        scope: HIDDEN.get(),
                    }],
                );
            }
            _ => {
                edit(&clerk, vec![BankOp::DeleteOffice { office }]);
            }
        }
        if reads.contains(&step) {
            seen.push(match s.pin().unwrap().standing(row).unwrap() {
                Some(Standing::Current { value: found, .. }) => Seen::Current(found),
                Some(Standing::Retired { .. }) => Seen::Retired,
                _ => Seen::Absent,
            });
        }
    }
    seen
}

#[test]
fn earlier_reads_never_sway_a_line_over_witnessed_rows() {
    let alone = [0, 1, 2, 3].map(|step| hidden_again(&[step])[0]);
    let (hidden, shown) = (Seen::Current(0), Seen::Retired);
    assert_eq!(alone, [hidden, shown, hidden, shown]);
    assert_eq!(hidden_again(&[0, 1, 2, 3]), alone);
}

#[test]
fn a_warm_nested_reading_still_binds_the_rights_it_needed() {
    let (home, s, lot) = world(&RamDisk::new());
    let price = |pin: &PinnedSnapshot<Bank>| {
        assert_eq!(pin.once::<Price>(lot).unwrap(), 14);
    };
    let pin = s.pin().unwrap();
    price(&pin);
    let before = worth_query_ops::OpsHome::new(&home)
        .memo_stats()
        .unwrap()
        .hits;
    price(&pin);
    assert!(
        worth_query_ops::OpsHome::new(&home)
            .memo_stats()
            .unwrap()
            .hits
            > before
    );
    let row = edit_lot(&s, lot, vec![BankOp::RequestOffer { lot }]).offers[0];
    assert!(matches!(
        s.pin().unwrap().standing(row).unwrap(),
        Some(Standing::Current { value: quote, .. }) if quote == 14
    ));
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    assert!(viewer.pin().unwrap().exists(row).unwrap());
    assert!(viewer.pin().unwrap().standing(row).unwrap().is_none());
}

#[test]
fn a_grandchild_that_changed_back_retires_the_original_offer_after_recovery() {
    let disk = RamDisk::new();
    let (home, s, lot) = world(&disk);
    let who = s.principal();
    let row = edit_lot(&s, lot, vec![BankOp::RequestOffer { lot }]).offers[0];
    let before = s.pin().unwrap().commit();
    let result = s.act(Run::fresh(Edit {
        ops: worth_query_decl::BoundedVec::new(vec![
            BankOp::RelyOnOffer { row, expect: 14 },
            BankOp::SetSize { lot, size: 9 },
        ])
        .unwrap(),
    }));
    assert!(
        matches!(result, Err(ref __e) if __e.code() == "REL_ASKED_THEN_CHANGED"),
        "{result:?}"
    );
    assert_eq!(s.pin().unwrap().commit(), before);
    for size in [9, 7] {
        edit(&s, vec![BankOp::SetSize { lot, size }]);
    }
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    drop((s, home));
    disk.crash();
    let home = builder(&disk, config_at(clock())).open().unwrap().0;
    let pin = home.session(who).unwrap().pin().unwrap();
    assert_eq!(pin.once::<Quote>(lot).unwrap(), 14);
    assert!(
        matches!(pin.standing(row).unwrap(), Some(Standing::Retired { historical: value }) if value == Some(14))
    );
}

#[test]
fn a_merged_offer_keeps_the_history_of_its_grandchild_on_the_source() {
    for changes_back in [false, true] {
        let (_home, s, lot) = world(&RamDisk::new());
        let branches = s.branches();
        let source = branches.create("source").unwrap();
        branches.switch(source).unwrap();
        let row = edit_lot(&s, lot, vec![BankOp::RequestOffer { lot }]).offers[0];
        if changes_back {
            for size in [8, 7] {
                edit(&s, vec![BankOp::SetSize { lot, size }]);
            }
        }
        branches.switch(MAIN).unwrap();
        edit(&s, vec![BankOp::SetNote { lot, note: 1 }]);
        let review = branches
            .review(worth_query_host::ReviewTarget::Merge(source))
            .unwrap();
        branches
            .merge_branch(source, Some(review.digest().unwrap()), None)
            .unwrap();
        let pin = s.pin().unwrap();
        let seen = pin.standing(row).unwrap();
        if changes_back {
            assert!(matches!(seen, Some(Standing::Retired { .. })));
        } else {
            assert!(matches!(seen, Some(Standing::Current { value, .. }) if value == 14));
        }
    }
}
