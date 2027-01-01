//! Decisions over the accepted prefix of an ordinary typed action.
use worth_query_ops::OpsDraftAdvancedExt;
mod keyed;

use super::super::fixture::text;
use super::pocket_totals::{add, allocation, pair};
use super::program::{
    account, act, act_teller, home_with_hooks, member, open_account, open_hub, Account, Allocation,
    Bank, BankHooks, BankOp, ByMemo, ByPocket, ClearingHub, Customer, Relabel, RelabelOp, NORTH,
    TELLER,
};
use super::sub_accounts::reader_of;
use crate::suite::bank_world::program::Memos;
use crate::suite::bank_world::program::Pockets;
use worth_query_decl::EntityRef;
use worth_query_host::{Draft, Error, GrantTarget, Home, Session, SnapshotRead};

fn current<A: worth_query_decl::lowering::Reads<Allocation>>(
    w: &mut Draft<'_, Bank, A>,
    owner: EntityRef<Account>,
    k: i64,
) -> Result<(u64, i128), Error> {
    let answer = w.staged_total::<ByPocket>(
        &worth_query_decl::lowering::GroupRef::<Pockets>::new(owner, (k,)),
    )?;
    Ok((answer.count(), answer.sum()))
}

fn opened_with_hooks() -> (Home<Bank>, Session<Bank>, EntityRef<Account>, BankHooks) {
    let hooks = BankHooks::default();
    let home = home_with_hooks(hooks.clone());
    let teller = member(&home, "teller", TELLER);
    let _ = hooks.actor.set(teller.principal());
    let owner = open_account(&teller, NORTH, open_hub(&teller), "ada").account;
    (home, teller, owner, hooks)
}

#[worth_query_host::action(
    name = "bank.prefix_pairs_check",
    writes(Account, Allocation, Customer)
)]
pub fn prefix_pairs_check(
    w: &mut Draft<'_, Bank, PrefixPairsCheck>,
    owner: EntityRef<Account>,
    hub: EntityRef<ClearingHub>,
) -> Result<EntityRef<Account>, Error> {
    let row = w.insert(allocation(owner, 7, 0))?;
    assert_eq!(current(w, owner, 7)?, (1, 0));
    w.set(row, Allocation::USD_CENTS, 100)?;
    assert_eq!(current(w, owner, 7)?, (1, 100));
    assert_eq!(
        w.staged_total::<ByMemo>(&worth_query_decl::lowering::GroupRef::<Memos>::new(
            owner,
            (0,)
        ))?
        .sum(),
        100
    );
    for (from, to) in [(7, 8), (8, 7)] {
        w.set(row, Allocation::POCKET, to)?;
        assert_eq!(current(w, owner, from)?, (0, 0));
        assert_eq!(current(w, owner, to)?, (1, 100));
    }
    w.delete(row)?;
    assert_eq!(current(w, owner, 7)?, (0, 0));
    w.in_scope(NORTH);
    let customer = w.insert(Customer { name: text("bea") })?;
    let born = w.insert(account(customer, hub, "bea"))?;
    assert_eq!(current(w, born, 7)?, (0, 0));
    w.insert(allocation(born, 7, -60))?;
    assert_eq!(current(w, born, 7)?, (1, -60));
    w.delete(owner)?;
    assert!(matches!(current(w, owner, 7), Err(ref __e) if __e.not_found() == Some(owner.id())));
    Ok(born)
}

#[derive(Debug)]
pub enum Withdrawal {
    Insufficient,
    Platform(Error),
}
impl From<Error> for Withdrawal {
    fn from(error: Error) -> Self {
        Self::Platform(error)
    }
}

#[worth_query_host::action(ephemeral,
    name = "bank.two_holds_withdrawal",
    subject = owner,
    writes(Allocation),
    reads(Account)
)]
pub fn two_holds_withdrawal(
    w: &mut Draft<'_, Bank, TwoHoldsWithdrawal>,
    owner: EntityRef<Account>,
    second: i64,
) -> Result<(u64, i128), Withdrawal> {
    for amount in [60, second] {
        if current(w, owner, 7)?.1 < i128::from(amount) {
            return Err(Withdrawal::Insufficient);
        }
        w.insert(allocation(owner, 7, -amount))?;
        if amount == 60 {
            assert_eq!(current(w, owner, 7)?, (2, 40));
        }
    }
    Ok(current(w, owner, 7)?)
}

#[worth_query_host::action(
    name = "bank.rebase_rival_holds",
    subject = owner,
    writes(Allocation),
    reads(Account),
    with = BankHooks
)]
pub fn rebase_rival_holds(
    w: &mut Draft<'_, Bank, RebaseRivalHolds>,
    hooks: &BankHooks,
    owner: EntityRef<Account>,
    left: EntityRef<Allocation>,
    right: EntityRef<Allocation>,
) -> Result<(), Withdrawal> {
    let available = current(w, owner, 7)?.1;
    let mut answers = hooks.answers.lock().unwrap();
    answers.push(available);
    let first = answers.len() == 1;
    drop(answers);
    if available < 60 {
        return Err(Withdrawal::Insufficient);
    }
    w.set(left, Allocation::USD_CENTS, -60)?;
    if first {
        let other = hooks
            .home
            .get()
            .unwrap()
            .session(*hooks.actor.get().unwrap())?;
        act_teller(
            &other,
            [
                BankOp::AssertPocketTotal {
                    owner,
                    pocket: 7,
                    expected_count: 3,
                    expected_sum: 100,
                },
                BankOp::SetAllocationCents {
                    allocation: right,
                    usd_cents: -60,
                },
            ],
        )?;
    }
    Ok(())
}

#[worth_query_host::action(
    name = "bank.empty_probe_check",
    subject = owner,
    writes(Account::LABEL),
    reads(Allocation),
    with = BankHooks
)]
pub fn empty_probe_check(
    w: &mut Draft<'_, Bank, EmptyProbeCheck>,
    hooks: &BankHooks,
    owner: EntityRef<Account>,
    unrelated: EntityRef<Account>,
    bucket: i64,
) -> Result<(), Error> {
    let count = w
        .staged_total::<ByPocket>(&worth_query_decl::lowering::GroupRef::<Pockets>::new(
            owner,
            (7,),
        ))?
        .count();
    let mut counts = hooks.counts.lock().unwrap();
    counts.push(count);
    let first = counts.len() == 1;
    drop(counts);
    if first {
        let other = hooks
            .home
            .get()
            .unwrap()
            .session(*hooks.actor.get().unwrap())?;
        act_teller(
            &other,
            [BankOp::InsertAllocation {
                account: owner,
                pocket: bucket,
                usd_cents: 0,
            }],
        )?;
    }
    w.set(unrelated, Account::LABEL, text("changed"))
}

#[worth_query_host::action(
    name = "bank.equal_pair_substitution",
    subject = owner,
    writes(Account, Allocation),
    with = BankHooks
)]
pub fn equal_pair_substitution(
    w: &mut Draft<'_, Bank, EqualPairSubstitution>,
    hooks: &BankHooks,
    owner: EntityRef<Account>,
    a: EntityRef<Allocation>,
    b: EntityRef<Allocation>,
    moved: bool,
) -> Result<(), Error> {
    if moved {
        w.set(a, Allocation::POCKET, 8)?;
    }
    let seen_now = current(w, owner, 7)?;
    let mut seen = hooks.seen_pairs.lock().unwrap();
    seen.push(seen_now);
    let first = seen.len() == 1;
    drop(seen);
    if moved {
        // Erase the move before seal. Only the read can retain its source dependency.
        w.set(a, Allocation::POCKET, 7)?;
    }
    if first {
        let other = hooks
            .home
            .get()
            .unwrap()
            .session(*hooks.actor.get().unwrap())?;
        act_teller(
            &other,
            [
                BankOp::SetAllocationCents {
                    allocation: a,
                    usd_cents: 70,
                },
                BankOp::SetAllocationCents {
                    allocation: b,
                    usd_cents: 30,
                },
            ],
        )?;
    }
    w.set(owner, Account::LABEL, text("accepted"))
}

#[worth_query_host::action(
    name = "bank.revocation_fence_check",
    writes(Allocation),
    reads(Account),
    with = BankHooks
)]
pub fn revocation_fence_check(
    w: &mut Draft<'_, Bank, RevocationFenceCheck>,
    hooks: &BankHooks,
    owner: EntityRef<Account>,
) -> Result<EntityRef<Allocation>, Error> {
    let mut tries = hooks.tries.lock().unwrap();
    *tries += 1;
    let first = *tries == 1;
    drop(tries);
    current(w, owner, 7)?;
    if first {
        hooks.home.get().unwrap().govern(|tx| {
            tx.revoke(
                GrantTarget::Scope(NORTH),
                worth_query_host::grant_named(b"teller@10"),
            )
        })?;
    }
    w.insert(allocation(owner, 7, -60))
}

#[test]
fn new_owner_and_each_edited_prefix_have_their_own_exact_pair() {
    let (_home, teller, owner, _) = opened_with_hooks();
    let before = teller.pin().unwrap();
    assert_eq!(pair(&before, owner, 7), (0, 0));
    let hub = open_hub(&teller);
    let born = act(&teller, PrefixPairsCheck { owner, hub }).unwrap();
    assert_eq!(pair(&teller.pin().unwrap(), born, 7), (1, -60));
}

#[test]
fn typed_batches_refusal_rolls_back_the_first_hold_too() {
    let (_home, teller, owner, _) = opened_with_hooks();
    add(&teller, owner, 100);
    let debit = |second| teller.act_ephemeral(TwoHoldsWithdrawal { owner, second });
    match debit(60) {
        Err(Withdrawal::Insufficient) => {}
        Err(Withdrawal::Platform(error)) => panic!("{error}"),
        other => panic!("unexpected debit {other:?}"),
    }
    assert_eq!(pair(&teller.pin().unwrap(), owner, 7), (1, 100));
    assert!(matches!(debit(40), Ok((3, 0))));
    assert_eq!(pair(&teller.pin().unwrap(), owner, 7), (3, 0));
}

#[test]
fn same_branch_rebase_retries_disjoint_holds_then_refuses_the_loser() {
    let (_home, teller, owner, hooks) = opened_with_hooks();
    add(&teller, owner, 100);
    let left = add(&teller, owner, 0);
    let right = add(&teller, owner, 0);
    let result = teller.execute_checked(
        &teller
            .plan(RebaseRivalHolds { owner, left, right })
            .unwrap(),
        None,
        |_| Ok::<(), Withdrawal>(()),
    );
    assert!(matches!(result, Err(Withdrawal::Insufficient)));
    assert_eq!(*hooks.answers.lock().unwrap(), [100, 40]);
    assert_eq!(pair(&teller.pin().unwrap(), owner, 7), (3, 40));
}

#[test]
fn empty_probe_detects_zero_but_ignores_an_adjacent_bucket() {
    for bucket in [7, 8] {
        let (_home, teller, owner, hooks) = opened_with_hooks();
        // Editing the observed owner itself also reads its incoming edges
        // during scope discovery. Use a genuinely unrelated row.
        let unrelated = open_account(&teller, NORTH, open_hub(&teller), "unrelated").account;
        let (_, receipt) = teller
            .observe_publication(|session| {
                session.act(EmptyProbeCheck {
                    owner,
                    unrelated,
                    bucket,
                })
            })
            .map(|(made, receipt)| (made, receipt.unwrap()))
            .unwrap();
        let counts = hooks.counts.lock().unwrap().clone();
        if bucket == 7 {
            assert_eq!(counts, [0, 1]);
            assert_eq!(receipt.attempts(), 2);
        } else {
            assert_eq!(counts, [0]);
            assert_eq!(receipt.attempts(), 1);
        }
    }
}

#[test]
fn equal_pair_substitution_fences_only_a_member_used_by_the_prefix() {
    for moved in [false, true] {
        let (_home, teller, owner, hooks) = opened_with_hooks();
        let a = add(&teller, owner, 100);
        let b = add(&teller, owner, 0);
        let (_, receipt) = teller
            .observe_publication(|session| {
                session.act(EqualPairSubstitution { owner, a, b, moved })
            })
            .map(|(made, receipt)| (made, receipt.unwrap()))
            .unwrap();
        let seen = hooks.seen_pairs.lock().unwrap().clone();
        if moved {
            assert_eq!(seen, [(1, 0), (1, 30)]);
            assert_eq!(receipt.attempts(), 2);
        } else {
            assert_eq!(seen, [(2, 100)]);
            assert_eq!(receipt.attempts(), 1);
        }
        assert_eq!(pair(&teller.pin().unwrap(), owner, 7), (2, 100));
    }
}

#[test]
fn disclosure_twins_refuse_hidden_and_absent_equally_and_revocation_fences_a_decision() {
    let (home, teller, owner, hooks) = opened_with_hooks();
    let hub = open_hub(&teller);
    let hidden = open_account(&teller, NORTH, hub, "hidden").account;
    let gone = open_account(&teller, NORTH, hub, "absent").account;
    act_teller(&teller, [BankOp::DeleteAccount { account: gone }]).unwrap();
    add(&teller, hidden, 99);
    let reader = reader_of(&home, "observer", owner);
    super::super::fixture::grant(
        &home,
        ("observer-commit", reader.principal()),
        &[worth_query_decl::Ability::Commit],
        GrantTarget::Branch(worth_query_host::MAIN),
    );
    let pin = reader.pin().unwrap();
    for id in [gone, hidden] {
        assert!(pin.get_view(id).unwrap().is_none());
        assert!(matches!(pin.view(id), Err(ref __e) if __e.not_found() == Some(id.id())));
    }
    act(
        &reader,
        Relabel::ops([RelabelOp::CheckHiddenPockets {
            accounts: vec![gone, hidden],
        }]),
    )
    .unwrap();

    let result = act(&teller, RevocationFenceCheck { owner });
    assert!(
        matches!(result, Err(ref __e) if __e.not_found() == Some(owner.id())),
        "{result:?}"
    );
    assert_eq!(*hooks.tries.lock().unwrap(), 2);
    assert_eq!(pair(&reader.pin().unwrap(), owner, 7), (0, 0));
}
