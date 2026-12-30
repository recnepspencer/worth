use super::super::fixture::unbounded_work;
use super::{
    admit, builder, clock, insert, measure, open, principal, schema, setup, total, view, Ability,
    EntityId, Error, Home, RamDisk, Schema, Tx, Value, BUCKET, CELL, HIDDEN, MAIN, MEMO, OWNER,
    PRICE, SCOPE, SHEET, SUM,
};
use worth_authz::{Grant, GrantTarget, Rights};
use worth_home::{CommitOutcome, ForkNote, MergeOptions, ReplayActor};
use worth_id::SchemaAspectId;
use worth_relational::InvariantDecl;
use worth_relational::{DurabilityPolicy, IndexDecl, Resolutions};

fn rule() -> InvariantDecl {
    InvariantDecl::nonnegative("bank.pocket_floor", CELL, SUM)
}

pub(crate) fn protected() -> Schema {
    builder()
        .reduction(measure("bank.cent"))
        .program_transitions(Ability::Approve)
        .invariant(rule())
        .build()
        .unwrap()
}

pub(crate) fn seeded(disk: &RamDisk) -> (Home, EntityId, [EntityId; 3]) {
    let home = open(disk, protected(), &clock());
    admit(&home, principal(1), SCOPE, &[Ability::Read, Ability::Write]);
    let (owner, rows) = home
        .act(MAIN, |tx| {
            let owner = tx.create_owner(SHEET, SCOPE)?;
            Ok((
                owner,
                [
                    insert(tx, owner, 7, 100)?,
                    insert(tx, owner, 7, 0)?,
                    insert(tx, owner, 7, 0)?,
                ],
            ))
        })
        .unwrap()
        .0;
    (home, owner, rows)
}

fn refused<T>(result: Result<T, Error>) {
    match result {
        Err(Error::RuleViolated {
            rule: "bank.pocket_floor",
            message,
        }) => assert_eq!(message, "the group total would be negative"),
        Err(error) => panic!("unexpected error {error:?}"),
        Ok(_) => panic!("negative group accepted"),
    }
}

fn price(tx: &mut Tx, row: EntityId, value: i64) -> Result<(), Error> {
    tx.put(row, PRICE, vec![Value::Int(value)])
}

#[test]
fn floor_requires_one_installed_input_and_binds_its_sources_and_unit() {
    assert!(builder().invariant(rule()).build().is_err());
    assert!(builder()
        .index(IndexDecl::Ordered {
            aspect: PRICE,
            field: 0
        })
        .invariant(InvariantDecl::nonnegative("ordered", CELL, PRICE))
        .build()
        .is_err());
    assert!(builder()
        .reduction(measure("bank.cent"))
        .invariant(InvariantDecl::nonnegative("foreign", SHEET, SUM))
        .build()
        .is_err());
    let second = SchemaAspectId::new(24);
    let measured = || builder().reduction(measure("bank.cent")).invariant(rule());
    assert!(measured().invariant(rule()).build().is_err());
    assert!(measured()
        .reduction(worth_relational::ReductionPlan::new::<super::Amount>(
            second,
            "bank.cent",
            vec![OWNER, BUCKET, PRICE],
            1,
            0
        ))
        .invariant(InvariantDecl::nonnegative("again", CELL, second))
        .build()
        .is_err());
    let digest = protected().invariant_digest();
    for (amount, unit) in [(PRICE, "bank.dollar"), (MEMO, "bank.cent")] {
        let schema = builder()
            .reduction(worth_relational::ReductionPlan::new::<super::Amount>(
                SUM,
                unit,
                vec![OWNER, BUCKET, amount],
                1,
                0,
            ))
            .invariant(rule())
            .build()
            .unwrap();
        assert_ne!(digest, schema.invariant_digest());
    }
}

#[test]
fn floor_authority_covers_equal_edits_deletions_cascade_and_destination() {
    let (home, owner, [credit, hold, _]) = seeded(&RamDisk::new());
    let actor = principal(2);
    admit(&home, actor, SCOPE, &[Ability::Write]);
    let refused = |outcome| {
        matches!(
            outcome,
            CommitOutcome::ProvenNoEffect(Error::Authz(worth_authz::Error::RowsOutOfReach {
                ability: Ability::Read,
                branch: MAIN,
                unreachable: 1,
            }))
        )
    };
    for operation in 0..4 {
        let mut tx = home.begin(MAIN, Some(actor.into())).unwrap();
        match operation {
            0 => price(&mut tx, hold, 0).unwrap(),
            1 => price(&mut tx, hold, -101).unwrap(),
            2 => {
                tx.delete(credit).unwrap();
            }
            _ => {
                tx.delete(owner).unwrap();
            }
        }
        let outcome = home.commit(tx);
        assert!(refused(outcome));
    }
    admit(&home, principal(1), HIDDEN, &[Ability::Write]);
    let mut tx = home.begin(MAIN, Some(principal(1).into())).unwrap();
    tx.move_scope(owner, HIDDEN).unwrap();
    assert!(refused(home.commit(tx)));
    assert_eq!(total(&home, owner, 7), (3, 100));
}

#[test]
fn stage_boundary_rejects_the_first_overdraft_but_allows_repair_inside_it() {
    let (home, owner, [_, hold, _]) = seeded(&RamDisk::new());
    let result = home.act(MAIN, |tx| {
        tx.stage(&unbounded_work(), |tx| price(tx, hold, -101))?;
        tx.stage(&unbounded_work(), |tx| price(tx, hold, -100))
    });
    assert!(
        matches!(result,Err(Error::Stage {stage:0,cause}) if matches!(*cause,Error::RuleViolated{..}))
    );
    assert_eq!(total(&home, owner, 7), (3, 100));
    home.act(MAIN, |tx| {
        tx.stage(&unbounded_work(), |tx| {
            price(tx, hold, -101)?;
            price(tx, hold, -100)
        })
    })
    .unwrap();
    assert_eq!(total(&home, owner, 7), (3, 0));
}

#[test]
fn replay_adoption_and_reverting_spent_credit_check_the_target() {
    let (home, owner, [credit, left, right]) = seeded(&RamDisk::new());
    let fork = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    let debit = home
        .act(fork, |tx| price(tx, right, -60))
        .unwrap()
        .1
        .commit()
        .unwrap();
    let gesture = home.begin_gesture(MAIN, None).unwrap();
    home.act(gesture, |tx| price(tx, right, -60)).unwrap();
    home.act(MAIN, |tx| price(tx, left, -60)).unwrap();
    refused(home.cherry_pick(MAIN, debit, ReplayActor::System, None));
    refused(home.adopt_gesture(gesture, ReplayActor::System, None));
    home.cancel_gesture(gesture).unwrap();
    assert_eq!(total(&home, owner, 7), (3, 40));
    let raise = home
        .act(MAIN, |tx| price(tx, credit, 150))
        .unwrap()
        .1
        .commit()
        .unwrap();
    home.cherry_pick(MAIN, debit, ReplayActor::System, None)
        .unwrap();
    refused(home.revert_commit(MAIN, raise, ReplayActor::System, None));
    assert_eq!(total(&home, owner, 7), (3, 30));
}

#[test]
fn reapplying_an_undone_merge_rechecks_the_depleted_parent() {
    let (home, owner, [_, left, right]) = seeded(&RamDisk::new());
    let fork = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    home.act(fork, |tx| price(tx, right, -60)).unwrap();
    home.act(MAIN, |tx| price(tx, left, -40)).unwrap();
    let merge = home
        .merge_branch(MAIN, fork, &MergeOptions::default(), None)
        .unwrap()
        .commit()
        .unwrap();
    home.undo(&home.expected_head(MAIN).unwrap(), None).unwrap();
    home.act(MAIN, |tx| price(tx, left, -60)).unwrap();
    refused(home.reapply_undone_merge(MAIN, merge, ReplayActor::System, None));
    assert_eq!(total(&home, owner, 7), (3, 40));
}

#[test]
fn reconcile_and_migration_use_proposed_rows_and_rewind_restores_real_coverage() {
    let disk = RamDisk::new();
    let (old, owner) = setup(&disk);
    let who = principal(1);
    let hold = old
        .act(MAIN, |tx| {
            tx.grant(&Grant::allow(
                principal(77),
                who,
                Rights::of(&[Ability::Approve]),
                GrantTarget::Branch(MAIN),
            ))?;
            insert(tx, owner, 7, -1)
        })
        .unwrap()
        .0;
    drop(old);
    let home = open(&disk, protected(), &clock());
    let bad = view(&home).commit();
    refused(home.reconcile_branch(MAIN));
    refused(home.with_program_transition(who, MAIN, |_| Ok::<_, Error>(())));
    assert_eq!(view(&home).commit(), bad);
    assert_eq!(total(&home, owner, 7), (1, -1));
    home.with_program_transition(who, MAIN, |tx| price(tx, hold, 0))
        .unwrap();
    assert!(home.reconciliation_status().unwrap().all_reconciled);
    home.undo(&home.expected_head(MAIN).unwrap(), None).unwrap();
    assert_eq!(total(&home, owner, 7), (1, -1));
    assert_eq!(home.reconciliation_status().unwrap().pending, [MAIN]);
    home.expected_head(MAIN)
        .and_then(|head| home.redo(&head, &head, None))
        .unwrap();
    assert!(home.reconciliation_status().unwrap().all_reconciled);
    home.undo(&home.expected_head(MAIN).unwrap(), None).unwrap();
    home.act(MAIN, |tx| tx.put(hold, MEMO, vec![Value::Int(9)]))
        .unwrap();
    assert_eq!(home.reconciliation_status().unwrap().pending, [MAIN]);
    drop(home);
    let old = open(&disk, schema(), &clock());
    old.act(MAIN, |tx| price(tx, hold, 10)).unwrap();
    drop(old);
    let home = open(&disk, protected(), &clock());
    home.reconcile_branch(MAIN).unwrap();
    assert!(home.reconciliation_status().unwrap().all_reconciled);
    assert_eq!(total(&home, owner, 7), (1, 10));
}

#[test]
fn fast_forward_requires_coverage_of_the_selected_source() {
    let disk = RamDisk::new();
    let (old, owner) = setup(&disk);
    let actor = principal(1);
    admit(&old, actor, SCOPE, &[Ability::Read, Ability::Write]);
    old.act(MAIN, |tx| {
        tx.grant(&Grant::allow(
            principal(88),
            actor,
            Rights::of(&[Ability::Merge]),
            GrantTarget::Branch(MAIN),
        ))
    })
    .unwrap();
    let fork = old
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    let hold = old.act(fork, |tx| insert(tx, owner, 7, -5)).unwrap().0;
    drop(old);
    let home = open(&disk, protected(), &clock());
    let options = MergeOptions {
        actor: Some(actor),
        ..MergeOptions::default()
    };
    let result = home.merge_branch(MAIN, fork, &options, None);
    assert!(
        matches!(
            result,
            Err(Error::Authz(worth_authz::Error::MissingRight {
                ability: Ability::Approve,
                ..
            }))
        ),
        "{result:?}"
    );
    refused(home.preview_merge(MAIN, fork, &Resolutions::new(), &unbounded_work()));
    refused(home.merge_branch(MAIN, fork, &MergeOptions::default(), None));
    assert_eq!(total(&home, owner, 7), (0, 0));
    home.act(fork, |tx| price(tx, hold, 1)).unwrap();
    home.reconcile_branch(fork).unwrap();
    assert!(
        home.preview_merge(MAIN, fork, &Resolutions::new(), &unbounded_work())
            .unwrap()
            .fast_forward
    );
    home.merge_branch(MAIN, fork, &options, None).unwrap();
    assert_eq!(total(&home, owner, 7), (1, 1));
}

#[test]
fn causal_impact_names_the_rule_on_its_sources_only() {
    let (home, _, [credit, _, _]) = seeded(&RamDisk::new());
    let pin = view(&home);
    for field in [OWNER, BUCKET, PRICE, MEMO] {
        let budget = worth_relational::CausalBudget {
            max_depth: 1,
            max_nodes: 8,
        };
        let impact = pin.impact(credit, field, budget).unwrap();
        assert!(impact.derived.iter().all(|(_, aspect)| *aspect != SUM));
        if field == MEMO {
            assert!(impact.invariants.is_empty());
        } else {
            assert_eq!(impact.invariants, ["bank.pocket_floor"]);
        }
    }
}

#[test]
fn equal_total_does_not_preserve_a_reviewed_source_head() {
    let (home, owner, [credit, left, right]) = seeded(&RamDisk::new());
    let fork = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    home.act(fork, |tx| price(tx, right, -41)).unwrap();
    home.act(MAIN, |tx| price(tx, left, -60)).unwrap();
    refused(home.preview_merge(MAIN, fork, &Resolutions::new(), &unbounded_work()));
    refused(home.merge_branch(MAIN, fork, &MergeOptions::default(), None));
    assert_eq!(total(&home, owner, 7), (3, 40));
    home.act(fork, |tx| price(tx, right, -40)).unwrap();
    let preview = home
        .preview_merge(MAIN, fork, &Resolutions::new(), &unbounded_work())
        .unwrap();
    home.act(fork, |tx| {
        price(tx, credit, 110)?;
        price(tx, right, -50)
    })
    .unwrap();
    let stale = MergeOptions {
        expected: Some(preview.proposal.digest()),
        ..MergeOptions::default()
    };
    assert!(matches!(
        home.merge_branch(MAIN, fork, &stale, None),
        Err(Error::MergePlanChanged)
    ));
    assert_eq!(total(&home, owner, 7), (3, 40));
    home.merge_branch(MAIN, fork, &MergeOptions::default(), None)
        .unwrap();
    assert_eq!(total(&home, owner, 7), (3, 0));
}

#[test]
fn scheduled_overdraft_spends_neither_occurrence_nor_effect() {
    use super::super::effect_ledger::intent;
    use worth_relational::ScheduleSpec;
    use worth_signal::{MissedTicks, Temporal, TickSpan};
    let clock = clock();
    let home = open(&RamDisk::new(), protected(), &clock);
    admit(&home, principal(1), SCOPE, &[Ability::Read]);
    let schedule = ScheduleSpec::new(
        principal(32),
        Temporal::Interval {
            period: TickSpan::new(1_000_000).unwrap(),
            missed: MissedTicks::CatchUpAll,
        },
        7,
    );
    let (owner, hold) = home
        .act(MAIN, |tx| {
            tx.define_schedule(schedule)?;
            let owner = tx.create_owner(SHEET, SCOPE)?;
            Ok((owner, insert(tx, owner, 7, 0)?))
        })
        .unwrap()
        .0;
    home.register_action(7, move |tx, _| {
        tx.enqueue_effect(intent(22));
        price(tx, hold, -60)
    })
    .unwrap();
    home.fire_due(MAIN).unwrap();
    clock.advance(std::time::Duration::from_secs(1)).unwrap();
    refused(home.fire_due(MAIN));
    assert!(home.effects().unwrap().is_empty());
    home.act(MAIN, |tx| insert(tx, owner, 7, 60)).unwrap();
    let fired = home.fire_due(MAIN).unwrap();
    assert_eq!(fired.len(), 1);
    assert_eq!(fired[0].occurrence.ordinal(), 1);
    assert_eq!(home.effects().unwrap().len(), 1);
    assert_eq!(total(&home, owner, 7), (2, 0));
}
