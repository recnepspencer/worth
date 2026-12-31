//! Decisions over the accepted prefix of an ordinary typed action.
use worth_query_ops::{OpsCommittedExt, OpsDraftAdvancedExt};
mod keyed;

use super::super::fixture::text;
use super::pocket_totals::{add, allocation, opened, pair};
use super::program::{
    account, act, open_account, open_hub, Account, Allocation, Bank, ByMemo, ByPocket, Customer,
    Relabel, Teller, NORTH,
};
use super::sub_accounts::reader_of;
use crate::suite::bank_world::program::Memos;
use crate::suite::bank_world::program::Pockets;
use worth_query_decl::EntityRef;
use worth_query_host::{Acted, Draft, Error, GrantTarget, Run, SnapshotRead};

fn current(
    w: &mut Draft<'_, Bank, Teller>,
    owner: EntityRef<Account>,
    k: i64,
) -> Result<(u64, i128), Error> {
    let answer = w.staged_total::<ByPocket>(
        &worth_query_decl::lowering::GroupRef::<Pockets>::new(owner, (k,)),
    )?;
    Ok((answer.count(), answer.sum()))
}

#[test]
fn new_owner_and_each_edited_prefix_have_their_own_exact_pair() {
    let (_home, teller, owner) = opened();
    let before = teller.pin().unwrap();
    let hub = open_hub(&teller);
    let born = act::<Teller, _>(&teller, |w| {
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
            assert_eq!(pair(&before, owner, 7), (0, 0));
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
        assert!(
            matches!(current(w, owner, 7), Err(ref __e) if __e.not_found() == Some(owner.id()))
        );
        Ok(born)
    })
    .unwrap();
    assert_eq!(pair(&teller.pin().unwrap(), born, 7), (1, -60));
}

#[derive(Debug)]
enum Withdrawal {
    Insufficient,
    Platform(Error),
}
impl From<Error> for Withdrawal {
    fn from(error: Error) -> Self {
        Self::Platform(error)
    }
}

#[test]
fn typed_batches_refusal_rolls_back_the_first_hold_too() {
    let (_home, teller, owner) = opened();
    add(&teller, owner, 100);
    let debit = |second| {
        teller.try_act::<_, _, Withdrawal>(Run::fresh(owner, Teller {}), |w, _| {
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
        })
    };
    match debit(60) {
        Err(Withdrawal::Insufficient) => {}
        Err(Withdrawal::Platform(error)) => panic!("{error}"),
        other => panic!("unexpected debit {other:?}"),
    }
    assert_eq!(pair(&teller.pin().unwrap(), owner, 7), (1, 100));
    assert!(matches!(debit(40), Ok(Acted::Executed((3, 0), _))));
    assert_eq!(pair(&teller.pin().unwrap(), owner, 7), (3, 0));
}

#[test]
fn same_branch_rebase_retries_disjoint_holds_then_refuses_the_loser() {
    let (home, teller, owner) = opened();
    let other = home.session(teller.principal()).unwrap();
    add(&teller, owner, 100);
    let left = add(&teller, owner, 0);
    let right = add(&teller, owner, 0);
    let mut answers = vec![];
    let result = teller.try_act::<_, _, Withdrawal>(Run::fresh(owner, Teller {}), |w, _| {
        let available = current(w, owner, 7)?.1;
        answers.push(available);
        if available < 60 {
            return Err(Withdrawal::Insufficient);
        }
        w.set(left, Allocation::USD_CENTS, -60)?;
        if answers.len() == 1 {
            act::<Teller, _>(&other, |d| {
                assert_eq!(current(d, owner, 7)?, (3, 100));
                d.set(right, Allocation::USD_CENTS, -60)
            })?;
        }
        Ok(())
    });
    assert!(matches!(result, Err(Withdrawal::Insufficient)));
    assert_eq!(answers, [100, 40]);
    assert_eq!(pair(&teller.pin().unwrap(), owner, 7), (3, 40));
}

#[test]
fn empty_probe_detects_zero_but_ignores_an_adjacent_bucket() {
    for bucket in [7, 8] {
        let (home, teller, owner) = opened();
        let other = home.session(teller.principal()).unwrap();
        // Editing the observed owner itself also reads its incoming edges
        // during scope discovery. Use a genuinely unrelated row.
        let unrelated = open_account(&teller, NORTH, open_hub(&teller), "unrelated").account;
        let mut counts = vec![];
        let (_, receipt) = teller
            .act(Run::fresh(owner, Relabel {}), |w, _| {
                counts.push(
                    w.staged_total::<ByPocket>(
                        &worth_query_decl::lowering::GroupRef::<Pockets>::new(owner, (7,)),
                    )?
                    .count(),
                );
                if counts.len() == 1 {
                    act::<Teller, _>(&other, |d| d.insert(allocation(owner, bucket, 0)))?;
                }
                w.set(unrelated, Account::LABEL, text("changed"))
            })
            .and_then(Acted::executed)
            .unwrap();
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
        let (home, teller, owner) = opened();
        let other = home.session(teller.principal()).unwrap();
        let a = add(&teller, owner, 100);
        let b = add(&teller, owner, 0);
        let mut seen = vec![];
        let (_, receipt) = teller
            .act(Run::fresh(owner, Teller {}), |w, _| {
                if moved {
                    w.set(a, Allocation::POCKET, 8)?;
                }
                seen.push(current(w, owner, 7)?);
                if moved {
                    // Erase the move before seal. Only the read can retain its source dependency.
                    w.set(a, Allocation::POCKET, 7)?;
                }
                if seen.len() == 1 {
                    act::<Teller, _>(&other, |d| {
                        d.set(a, Allocation::USD_CENTS, 70)?;
                        d.set(b, Allocation::USD_CENTS, 30)
                    })?;
                }
                w.set(owner, Account::LABEL, text("accepted"))
            })
            .and_then(Acted::executed)
            .unwrap();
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
    let (home, teller, owner) = opened();
    let hub = open_hub(&teller);
    let hidden = open_account(&teller, NORTH, hub, "hidden").account;
    let gone = open_account(&teller, NORTH, hub, "absent").account;
    act::<Teller, _>(&teller, |w| w.delete(gone)).unwrap();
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
    act::<Relabel, _>(&reader, |w| {
        for id in [gone, hidden] {
            assert!(
                matches!(w.staged_total::<ByPocket>(&worth_query_decl::lowering::GroupRef::<Pockets>::new(id,(7,))), Err(ref __e) if __e.not_found() == Some(id.id()))
            );
        }
        Ok(())
    })
    .unwrap();

    let mut tries = 0;
    let result = act::<Teller, _>(&teller, |w| {
        tries += 1;
        current(w, owner, 7)?;
        if tries == 1 {
            home.govern(|tx| {
                tx.revoke(
                    GrantTarget::Scope(NORTH),
                    worth_query_host::grant_named(b"teller@10"),
                )
            })?;
        }
        w.insert(allocation(owner, 7, -60))
    });
    assert!(
        matches!(result, Err(ref __e) if __e.not_found() == Some(owner.id())),
        "{result:?}"
    );
    assert_eq!(tries, 2);
    assert_eq!(pair(&reader.pin().unwrap(), owner, 7), (0, 0));
}
