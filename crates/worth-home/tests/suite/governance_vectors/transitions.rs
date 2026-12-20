//! A program transition, the one route a principal moves `MAIN` by that
//! answers to the gates and its own right alone.

use worth_authz::{AbilityId, Rights};
use worth_relational::Tx;

use super::super::governed::{builder, rebac, NO_BAD};
use super::*;

/// The right the program declares for migrating a branch.
const MIGRATE: Ability = Ability::Custom(AbilityId::named("governed.labels", "migrate"));

fn migrating(policy: BranchPolicyDecl) -> Schema {
    let program = builder(policy, None, &[]).program_transitions(MIGRATE);
    let policy = rebac().with_abilities(Rights::NONE.with(MIGRATE));
    program.policy(policy).build().unwrap()
}

fn gated() -> BranchPolicyDecl {
    BranchPolicyDecl::new(POLICY).gate(no_bad(Bypass::By(OVERRIDE)))
}

/// What a transition of `MAIN` by `ALICE`, holding `rights`, answers when it
/// renames a row to `name` and prices it at `price`.
fn transitioned(rights: &[Ability], closed: bool, name: &str, price: i64) -> u64 {
    let disk = RamDisk::new();
    let home = open(&disk, migrating(gated()), &clock());
    let row = home.act(MAIN, |tx| item(tx, "base", 1)).unwrap().0;
    grant(&home, ALICE, rights, GrantTarget::Branch(MAIN));
    match closed {
        true => govern_merges(&home, MAIN),
        false => govern(&home, MAIN),
    }
    drop(home);
    let reviewed = gated().approval(price_review());
    let home = open(&disk, migrating(reviewed), &clock());
    let before = home.branch(MAIN).unwrap().head();
    let cell = Cell {
        row,
        source: MAIN,
        picked: before,
        made: None,
        removed: None,
        undone: None,
    };
    let migrate = |tx: &mut Tx| {
        tx.put(row, NAME, vec![Value::text(name)])?;
        tx.put(row, PRICE, vec![Value::Int(price)])
    };
    let outcome = home.with_program_transition(principal(ALICE), MAIN, migrate);
    let refused = outcome.is_err();
    let code = match outcome.map(|(_, receipt)| receipt) {
        Err(Error::Authz(AuthzError::MissingRight { ability, .. })) if ability == MIGRATE => 4,
        // The model's gate refusal is opaque here. MIGRATE grants no row read.
        Err(Error::Authz(AuthzError::RowsOutOfReach {
            ability: Ability::Read,
            branch: MAIN,
            unreachable: 1,
        })) if name == "bad" => 3,
        Err(Error::GateRefused { .. }) => panic!("a transition disclosed an unread label"),
        outcome => code(&home, &cell, outcome),
    };
    if refused {
        assert_eq!(home.branch(MAIN).unwrap().head(), before);
    } else {
        let waived = name == "bad";
        let account = newest(&home, MAIN);
        assert_eq!(account.bypassed, vec![NO_BAD; usize::from(waived)]);
        assert!(account.approvers.is_empty());
    }
    code
}

#[test]
fn a_transition_answers_to_its_own_right_and_the_gates_as_the_lean_model_says() {
    let mut answers = Vec::new();
    let bits = [false, true];
    for may in bits {
        for closed in bits {
            for price in [1, 2] {
                for name in ["good", "bad"] {
                    for overrides in bits {
                        let mut rights = vec![Ability::Enter];
                        rights.extend(may.then_some(MIGRATE));
                        rights.extend(overrides.then_some(Ability::Custom(OVERRIDE)));
                        answers.push(transitioned(&rights, closed, name, price));
                    }
                }
            }
        }
    }
    assert_eq!(answers, lean_vector(LEAN, "transitionVector"));
}
