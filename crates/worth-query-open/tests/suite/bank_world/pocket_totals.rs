//! The account is the authority boundary. Allocations alone supply the amounts.
mod subjects;

use super::program::{
    act_teller, diverge, home, member, merge, open_account, open_hub, Account, Allocation, Bank,
    BankHooks, BankOp, ByPocket, NORTH, TELLER,
};
use super::sub_accounts::reader_of;
use crate::suite::bank_world::program::Memos;
use crate::suite::bank_world::program::Pockets;
use worth_query_decl::EntityRef;
use worth_query_host::{GrantTarget, Home, PinnedSnapshot, Session, SnapshotRead};

pub(super) fn opened() -> (Home<Bank>, Session<Bank>, EntityRef<Account>) {
    let home = home();
    let teller = member(&home, "teller", TELLER);
    let owner = open_account(&teller, NORTH, open_hub(&teller), "ada").account;
    (home, teller, owner)
}

pub(super) fn allocation(account: EntityRef<Account>, pocket: i64, usd_cents: i64) -> Allocation {
    Allocation {
        account,
        pocket,
        usd_cents,
        memo_code: 0,
    }
}
pub(super) fn add(
    teller: &Session<Bank>,
    owner: EntityRef<Account>,
    amount: i64,
) -> EntityRef<Allocation> {
    act_teller(
        teller,
        [BankOp::InsertAllocation {
            account: owner,
            pocket: 7,
            usd_cents: amount,
        }],
    )
    .unwrap()
    .allocations[0]
}

pub(super) fn pair(
    pin: &PinnedSnapshot<Bank>,
    owner: EntityRef<Account>,
    bucket: i64,
) -> (u64, i128) {
    let result = pin
        .reduction::<ByPocket>(&worth_query_decl::lowering::GroupRef::<Pockets>::new(
            owner,
            (bucket,),
        ))
        .unwrap();
    let worth_query_decl::lowering::Reduced::Complete(sum) = result else {
        panic!("missing pocket")
    };
    sum.total().unwrap()
}
fn stale(pin: &PinnedSnapshot<Bank>, owner: EntityRef<Account>) {
    assert!(
        matches!(pin.reduction::<ByPocket>(&worth_query_decl::lowering::GroupRef::<Pockets>::new(owner,(7,))).map_err(worth_query_runtime::error_into_inner),Err(worth_query_runtime::ErrorInner::SnapshotStale{commit}) if commit==pin.commit())
    );
}

#[test]
fn exact_signed_extremes_and_empty_groups() {
    let (_home, teller, owner) = opened();
    assert_eq!(pair(&teller.pin().unwrap(), owner, 7), (0, 0));
    let zero = add(&teller, owner, 0);
    let min = add(&teller, owner, i64::MIN);
    add(&teller, owner, i64::MAX);
    add(&teller, owner, 1);
    let before = teller.pin().unwrap();
    // Two logical aliases share the physical ordered slot before both measures.
    let by_memo = before
        .reduction::<super::program::ByMemo>(&worth_query_decl::lowering::GroupRef::<Memos>::new(
            owner,
            (0,),
        ))
        .unwrap();
    assert!(
        matches!(by_memo,worth_query_decl::lowering::Reduced::Complete(s) if s.total()==Some((4,0)))
    );
    assert_eq!(pair(&before, owner, 0), (0, 0));
    assert_eq!(pair(&before, owner, 7), (4, 0));
    act_teller(&teller, [BankOp::DeleteAllocation { allocation: min }]).unwrap();
    stale(&before, owner);
    assert_eq!(pair(&teller.pin().unwrap(), owner, 7), (3, 1_i128 << 63));
    act_teller(&teller, [BankOp::DeleteAllocation { allocation: zero }]).unwrap();
    assert_eq!(pair(&teller.pin().unwrap(), owner, 7), (2, 1_i128 << 63));
}

#[test]
fn moving_and_repricing_preserve_the_old_price_only_on_a_retained_head() {
    let (_home, teller, owner) = opened();
    let row = add(&teller, owner, 100);
    let before = teller.pin().unwrap();
    act_teller(
        &teller,
        [BankOp::SetAllocationPocket {
            allocation: row,
            pocket: 8,
        }],
    )
    .unwrap();
    let moved = teller.pin().unwrap();
    assert_eq!(pair(&moved, owner, 7), (0, 0));
    assert_eq!(pair(&moved, owner, 8), (1, 100));
    assert_eq!(pair(&before, owner, 7), (1, 100));
    stale(
        &teller
            .pin_at(worth_query_host::PinTarget::Commit(before.commit()))
            .unwrap(),
        owner,
    );
    act_teller(
        &teller,
        [
            BankOp::SetAllocationPocket {
                allocation: row,
                pocket: i64::MIN,
            },
            BankOp::SetAllocationPocket {
                allocation: row,
                pocket: i64::MAX,
            },
            BankOp::SetAllocationCents {
                allocation: row,
                usd_cents: -60,
            },
        ],
    )
    .unwrap();
    let after = teller.pin().unwrap();
    assert_eq!(pair(&after, owner, 8), (0, 0));
    assert_eq!(pair(&after, owner, i64::MAX), (1, -60));
    assert_eq!(pair(&moved, owner, 8), (1, 100));
    act_teller(
        &teller,
        [
            BankOp::InsertAllocation {
                account: owner,
                pocket: 7,
                usd_cents: 55,
            },
            BankOp::DeleteLastAllocation,
            BankOp::DeleteAllocation { allocation: row },
        ],
    )
    .unwrap();
    let pin = teller.pin().unwrap();
    assert_eq!(pair(&pin, owner, i64::MAX), (0, 0));
    assert_eq!(pair(&pin, owner, 7), (0, 0));
}

#[test]
fn equal_totals_do_not_cancel_a_swap_of_member_values() {
    let (_home, teller, owner) = opened();
    let a = add(&teller, owner, 100);
    let b = add(&teller, owner, 0);
    act_teller(
        &teller,
        [
            BankOp::SetAllocationCents {
                allocation: a,
                usd_cents: 0,
            },
            BankOp::SetAllocationCents {
                allocation: b,
                usd_cents: 100,
            },
        ],
    )
    .unwrap();
    let before = teller.pin().unwrap();
    assert_eq!(pair(&before, owner, 7), (2, 100));
    act_teller(&teller, [BankOp::DeleteAllocation { allocation: b }]).unwrap();
    assert_eq!(pair(&teller.pin().unwrap(), owner, 7), (1, 0));
}

#[test]
fn same_scope_is_not_the_same_owner_and_revocation_reaches_cached_pins() {
    let (home, teller, owner) = opened();
    let hub = open_hub(&teller);
    let other = open_account(&teller, NORTH, hub, "bea").account;
    let absent = open_account(&teller, NORTH, hub, "gone").account;
    act_teller(&teller, [BankOp::DeleteAccount { account: absent }]).unwrap();
    add(&teller, owner, 4);
    for _ in 0..10 {
        add(&teller, other, -3);
    }
    assert_eq!(pair(&teller.pin().unwrap(), other, 7), (10, -30));
    let reader = reader_of(&home, "reader", owner);
    let pin = reader.pin().unwrap();
    assert_eq!(pair(&pin, owner, 7), (1, 4));
    let unavailable = |id: EntityRef<Account>| {
        assert!(matches!(
            pin.reduction::<ByPocket>(&worth_query_decl::lowering::GroupRef::<Pockets>::new(
                id,
                (7,)
            )),
            Ok(worth_query_decl::lowering::Reduced::Undisclosed)
        ))
    };
    unavailable(other);
    unavailable(absent);
    home.govern(|tx| {
        tx.revoke(
            GrantTarget::Entity(owner.id()),
            worth_query_host::grant_named(b"reader@account"),
        )
    })
    .unwrap();
    unavailable(owner);
    super::super::fixture::grant(
        &home,
        ("restored", reader.principal()),
        &[worth_query_decl::Ability::Read],
        GrantTarget::Entity(owner.id()),
    );
    stale(&pin, owner);
    assert_eq!(pair(&reader.pin().unwrap(), owner, 7), (1, 4));
}

#[test]
fn merge_uses_both_field_winners_and_rewinds_invalidate_even_identical_heads() {
    let (_home, teller, owner) = opened();
    let row = add(&teller, owner, 100);
    add(&teller, owner, 11);
    let (fork, review) = diverge(
        &teller,
        [BankOp::SetAllocationCents {
            allocation: row,
            usd_cents: 70,
        }],
        [BankOp::SetAllocationPocket {
            allocation: row,
            pocket: 8,
        }],
    );
    assert!(review.conflicts().is_empty());
    merge(&teller, fork, None);
    let check = |price: i64| {
        let pin = teller.pin().unwrap();
        let actual = pin.row(row).unwrap();
        assert_eq!((actual.pocket, actual.usd_cents), (8, price));
        assert_eq!(pair(&pin, owner, 7), (1, 11));
        assert_eq!(pair(&pin, owner, 8), (1, i128::from(price)));
        pin
    };
    let merged = check(70);
    teller
        .history()
        .undo(&teller.branch_head().unwrap())
        .unwrap();
    check(100);
    stale(&merged, owner);
    let tip = teller
        .pin_at(worth_query_host::PinTarget::Commit(merged.commit()))
        .unwrap();
    teller
        .history()
        .redo(&teller.branch_head().unwrap())
        .unwrap();
    assert_eq!(check(70).commit(), merged.commit());
    stale(&tip, owner);
    stale(&merged, owner);
}

#[test]
fn fast_forward_branch_removal_and_second_parent_selection_need_new_pins() {
    use worth_query_decl::Ability;
    use worth_query_host::MAIN;
    let (home, teller, owner) = opened();
    let row = add(&teller, owner, 100);
    let branches = teller.branches();
    let side = branches.create("side").unwrap();
    super::super::fixture::grant(
        &home,
        ("delete-side", teller.principal()),
        &[Ability::Delete],
        GrantTarget::Branch(side),
    );
    let before = teller.pin().unwrap();
    branches.switch(side).unwrap();
    act_teller(
        &teller,
        [BankOp::SetAllocationCents {
            allocation: row,
            usd_cents: 70,
        }],
    )
    .unwrap();
    let retained = teller.pin().unwrap();
    branches.switch(MAIN).unwrap();
    merge(&teller, side, None);
    stale(&before, owner);
    assert_eq!(pair(&teller.pin().unwrap(), owner, 7), (1, 70));
    branches.delete("side").unwrap();
    stale(&retained, owner);
    let fork = branches.create("sibling").unwrap();
    branches.switch(fork).unwrap();
    add(&teller, owner, 21);
    let second = teller.pin().unwrap().commit();
    branches.switch(MAIN).unwrap();
    add(&teller, owner, 23);
    merge(&teller, fork, None);
    stale(
        &teller
            .pin_at(worth_query_host::PinTarget::Commit(second))
            .unwrap(),
        owner,
    );
    assert_eq!(pair(&teller.pin().unwrap(), owner, 7), (3, 114));
}

#[test]
fn replacing_a_member_with_the_same_price_changes_the_membership_stamp() {
    let (_home, teller, owner) = opened();
    let old = add(&teller, owner, 1);
    let before = teller.pin().unwrap();
    act_teller(
        &teller,
        [
            BankOp::DeleteAllocation { allocation: old },
            BankOp::InsertAllocation {
                account: owner,
                pocket: 7,
                usd_cents: 1,
            },
        ],
    )
    .unwrap();
    assert_eq!(pair(&teller.pin().unwrap(), owner, 7), (1, 1));
    stale(&before, owner);
}

#[test]
fn release_discards_a_computed_total_on_rewind_or_revocation() {
    use super::super::bookmark_races::race_clock;
    use super::super::fixture::HOME;
    use worth_query_open::{CursorKey, HomeConfig, RamDisk, RamMedia};
    let clock = race_clock();
    let config = HomeConfig::new(HOME, clock.clone(), CursorKey::new([7; 32]));
    let (home, _) = super::program::pricing(worth_query_open::HomeBuilder::<Bank>::new(
        RamMedia::new(&RamDisk::new()),
        config,
    ))
    .provide(BankHooks::default())
    .open()
    .unwrap();
    let teller = member(&home, "teller", TELLER);
    let owner = open_account(&teller, NORTH, open_hub(&teller), "ada").account;
    let row = add(&teller, owner, 5);
    act_teller(
        &teller,
        [BankOp::SetAllocationCents {
            allocation: row,
            usd_cents: 6,
        }],
    )
    .unwrap();
    let reader = reader_of(&home, "observer", owner);
    let pin = reader.pin().unwrap();
    assert_eq!(pair(&pin, owner, 7), (1, 6));
    // First clock sample admits the read. The second acquires its release root.
    clock.arm(1, move || {
        teller
            .history()
            .undo(&teller.branch_head().unwrap())
            .unwrap();
        teller
            .history()
            .redo(&teller.branch_head().unwrap())
            .unwrap();
    });
    stale(&pin, owner);
    assert!(clock.ran());
    let pin = reader.pin().unwrap();
    assert_eq!(pair(&pin, owner, 7), (1, 6));
    clock.arm(1, move || {
        home.govern(|tx| {
            tx.revoke(
                GrantTarget::Entity(owner.id()),
                worth_query_host::grant_named(b"observer@account"),
            )
        })
        .unwrap();
    });
    assert!(matches!(
        pin.reduction::<ByPocket>(&worth_query_decl::lowering::GroupRef::<Pockets>::new(
            owner,
            (7,)
        )),
        Ok(worth_query_decl::lowering::Reduced::Undisclosed)
    ));
    assert!(clock.ran());
}

#[test]
fn checkpoint_and_uncheckpointed_tail_reopen_in_fresh_processes() {
    use super::super::directory_open::in_directory;
    use super::super::fixture::{clock, HOME};
    use std::{
        fs,
        path::Path,
        process::{self, Command},
    };
    use worth_query_decl::EntityId;
    use worth_query_open::{CursorKey, DirectoryMode, HomeConfig};
    const WRITER: &str = "WORTH_POCKET_WRITER";
    const EDITOR: &str = "WORTH_POCKET_EDITOR";
    let open = |path: &Path, mode| {
        let config = HomeConfig::new(HOME, clock(), CursorKey::new([7; 32]));
        super::program::pricing(worth_query_open::HomeBuilder::<Bank>::directory(
            path, mode, config,
        ))
        .provide(BankHooks::default())
        .open()
        .unwrap()
    };
    if let Some(path) = std::env::var_os(WRITER) {
        let path = Path::new(&path);
        let (home, _) = open(path, DirectoryMode::CreateOnly);
        let teller = member(&home, "teller", TELLER);
        let owner = open_account(&teller, NORTH, open_hub(&teller), "ada").account;
        let row = add(&teller, owner, 100);
        fs::write(path.with_extension("row"), row.id().to_le_bytes()).unwrap();
        worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
        process::exit(41);
    }
    let reopen = |path: &Path, edit: bool| {
        let row = EntityRef::<Allocation>::new(EntityId::from_le_bytes(
            fs::read(path.with_extension("row"))
                .unwrap()
                .try_into()
                .unwrap(),
        ))
        .unwrap();
        let (home, report) = open(path, DirectoryMode::ExistingOnly);
        assert!(report.from_checkpoint);
        if !edit {
            assert!(report.replayed > 0);
        }
        let who = worth_query_ops::OpsHome::new(&home)
            .governance()
            .find_principal(b"teller")
            .unwrap()
            .0;
        let teller = home.session(who).unwrap();
        let pin = teller.pin().unwrap();
        let loaded = pin.row(row).unwrap();
        assert_eq!(loaded.usd_cents, if edit { 100 } else { 70 });
        assert_eq!(
            pair(&pin, loaded.account, 7),
            (1, i128::from(loaded.usd_cents))
        );
        if edit {
            act_teller(
                &teller,
                [BankOp::SetAllocationCents {
                    allocation: row,
                    usd_cents: 70,
                }],
            )
            .unwrap();
            assert_eq!(pair(&teller.pin().unwrap(), loaded.account, 7), (1, 70));
            assert_eq!(pair(&pin, loaded.account, 7), (1, 100));
        }
    };
    if let Some(path) = std::env::var_os(EDITOR) {
        reopen(Path::new(&path), true);
        process::exit(42);
    }
    in_directory("pocket-reopen", |path| {
        for (stage, code) in [(WRITER, 41), (EDITOR, 42)] {
            let status=Command::new(std::env::current_exe().unwrap())
                .args(["--exact","suite::bank_world::pocket_totals::checkpoint_and_uncheckpointed_tail_reopen_in_fresh_processes"])
                .env(stage,path).status().unwrap();
            assert_eq!(status.code(), Some(code));
        }
        reopen(path, false);
    });
}
