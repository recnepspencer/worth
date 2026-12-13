//! The same decisions are available from resident and checkpointed parents.

use worth_authz::{Ability, FieldPolicy, GrantTarget};
use worth_home::{Home, MergeOptions, ReplayActor};
use worth_id::{BranchId, CommitId, EntityId, SchemaAspectId};
use worth_relational::{
    AspectDecl, AspectMerge, MergeDecision, NameInput, NameSpec, NamingBatch, NamingScheme,
    OfEntity, Schema, Side, MAIN,
};
use worth_store::RamDisk;
use worth_value::Value;

use super::fixture::{clock, open, principal, NODE, SCOPE};
use super::governed::{fork, grant};

const SAME: SchemaAspectId = SchemaAspectId::new(1);
const LOCAL: SchemaAspectId = SchemaAspectId::new(2);
const INCOMING: SchemaAspectId = SchemaAspectId::new(3);
const COUNT: SchemaAspectId = SchemaAspectId::new(4);
const CHOICE: SchemaAspectId = SchemaAspectId::new(5);
const REFERENCE: SchemaAspectId = SchemaAspectId::new(6);
const TAGS: SchemaAspectId = SchemaAspectId::new(7);
const READER: u64 = 7;

fn schema() -> Schema {
    let mut builder = Schema::builder().table(NODE).naming(NamingScheme::new(1));
    for field in [SAME, LOCAL, INCOMING, CHOICE, REFERENCE] {
        builder = builder.aspect(AspectDecl::field(field, NODE, FieldPolicy::Open));
    }
    builder
        .aspect(AspectDecl::counter(COUNT, NODE, 0, 100))
        .aspect(AspectDecl::field(TAGS, NODE, FieldPolicy::Open).merged(AspectMerge::AdditiveSet))
        .build()
        .unwrap()
}

fn allow(home: &Home, branch: BranchId) {
    grant(
        home,
        READER,
        &[Ability::Enter, Ability::Read],
        GrantTarget::Branch(branch),
    );
}

fn check(home: &Home, row: EntityId, branch: BranchId) {
    let view = home.view(MAIN, principal(READER), None).unwrap();
    use MergeDecision::*;
    for (aspect, expected) in [
        (SAME, Converged),
        (LOCAL, KeptTarget),
        (INCOMING, TookSource),
        (
            COUNT,
            AutoLaw(AspectMerge::Counter {
                minimum: 0,
                maximum: 100,
            }),
        ),
        (CHOICE, ManualResolution),
        (REFERENCE, LineagePrecedence),
    ] {
        let found = view.why_merged(row, aspect).unwrap().unwrap();
        assert_eq!(
            (found.decision, found.source_branch),
            (expected, Some(branch))
        );
    }
    assert_eq!(view.why_merged(row, TAGS).unwrap(), None);
    assert_eq!(
        view.get(row, COUNT)
            .unwrap()
            .unwrap()
            .field(0)
            .unwrap()
            .value(),
        Some(&Value::Int(14))
    );
}

#[test]
fn all_field_decisions_survive_a_cold_checkpoint_reopen() {
    let disk = RamDisk::new();
    let home = open(&disk, schema(), &clock());
    grant(&home, READER, &[Ability::Read], GrantTarget::Scope(SCOPE));
    allow(&home, MAIN);
    let ((row, name), _) = home
        .act(MAIN, |tx| {
            let row = tx.create(NODE, 0, SCOPE)?;
            let holder = tx.create(NODE, 0, SCOPE)?;
            let name = tx.name_entity(holder, &NameSpec::new(1, b"record"))?.0;
            tx.put(row, REFERENCE, vec![Value::name(name.id())])?;
            tx.put(row, COUNT, vec![Value::Int(10)])?;
            Ok((row, name))
        })
        .unwrap();
    let branch = fork(&home);
    allow(&home, branch);
    for (side, field, value) in [(MAIN, LOCAL, 1), (branch, INCOMING, 2)] {
        home.act(side, |tx| {
            tx.put(row, SAME, vec![Value::Int(3)])?;
            tx.put(row, field, vec![Value::Int(value)])?;
            tx.put(row, COUNT, vec![Value::Int(12)])?;
            tx.put(row, CHOICE, vec![Value::Int(value)])?;
            if side == branch {
                let mut batch = NamingBatch::<OfEntity>::new();
                batch.retire(NameInput::Existing(name));
                tx.name(&batch)?;
            }
            Ok(())
        })
        .unwrap();
    }
    let mut options = MergeOptions::default();
    options.resolutions.choose_aspect(row, CHOICE, Side::Source);
    home.merge_branch(MAIN, branch, &options, None).unwrap();
    check(&home, row, branch);
    home.checkpoint().unwrap();
    drop(home);
    check(&open(&disk, schema(), &clock()), row, branch);
}

#[test]
fn a_law_required_by_either_base_is_reported_in_both_base_orders() {
    let mut orders = [false; 2];
    for seed in 1..=32 {
        let home = open(&RamDisk::new(), schema(), &clock());
        grant(&home, READER, &[Ability::Read], GrantTarget::Scope(SCOPE));
        allow(&home, MAIN);
        let row = home.act(MAIN, |tx| tx.create(NODE, 0, SCOPE)).unwrap().0;
        let right = fork(&home);
        let put = |branch, field, values| {
            home.act(branch, |tx| tx.put(row, field, values))
                .unwrap()
                .1
                .commit()
                .unwrap()
        };
        let left_base = put(MAIN, TAGS, vec![Value::Int(1)]);
        let left = fork(&home);
        let right_base = put(right, LOCAL, vec![Value::Int(seed)]);
        let merge = MergeOptions::default();
        home.merge_branch(MAIN, right, &merge, None).unwrap();
        home.merge_branch(right, left, &merge, None).unwrap();
        put(right, TAGS, vec![Value::Int(1), Value::Int(2)]);
        let bases = home.divergence((MAIN, right)).unwrap().bases;
        assert_eq!(bases.len(), 2);
        assert!(bases.contains(&left_base) && bases.contains(&right_base));
        orders[usize::from(bases[0] == left_base)] = true;
        home.merge_branch(MAIN, right, &merge, None).unwrap();
        let view = home.view(MAIN, principal(READER), None).unwrap();
        let result = view.why_merged(row, TAGS).unwrap().unwrap();
        assert_eq!(
            result.decision,
            MergeDecision::AutoLaw(AspectMerge::AdditiveSet)
        );
        if orders == [true, true] {
            break;
        }
    }
    assert_eq!(orders, [true, true]);
}

#[test]
fn a_reapplied_merge_without_an_account_uses_the_original_delta_after_revert() {
    let disk = RamDisk::new();
    let home = open(&disk, schema(), &clock());
    grant(&home, READER, &[Ability::Read], GrantTarget::Scope(SCOPE));
    allow(&home, MAIN);
    let row = home
        .act(MAIN, |tx| {
            let row = tx.create(NODE, 0, SCOPE)?;
            tx.put(row, INCOMING, vec![Value::Int(1)])?;
            tx.put(row, LOCAL, vec![Value::Int(0)])?;
            Ok(row)
        })
        .unwrap()
        .0;
    let branch = fork(&home);
    home.act(MAIN, |tx| tx.put(row, LOCAL, vec![Value::Int(3)]))
        .unwrap();
    home.act(branch, |tx| tx.put(row, INCOMING, vec![Value::Int(2)]))
        .unwrap();
    home.merge_branch(MAIN, branch, &MergeOptions::default(), None)
        .unwrap();
    let merged = home.branch(MAIN).unwrap().head();
    home.revert_commit(MAIN, merged, ReplayActor::System, None)
        .unwrap();
    home.reapply_undone_merge(MAIN, merged, ReplayActor::System, None)
        .unwrap();
    let check = |home: &Home| {
        let view = home.view(MAIN, principal(READER), None).unwrap();
        assert_eq!(view.commit_meta().unwrap(), None);
        let value = view.get(row, INCOMING).unwrap().unwrap();
        assert_eq!(value.field(0).unwrap().value(), Some(&Value::Int(2)));
        assert_eq!(
            view.why_merged(row, INCOMING).unwrap().unwrap().decision,
            MergeDecision::TookSource
        );
        assert_eq!(view.why_merged(row, LOCAL).unwrap(), None);
    };
    check(&home);
    home.checkpoint().unwrap();
    drop(home);
    check(&open(&disk, schema(), &clock()));
}

#[test]
fn repeated_counter_replays_use_the_original_merge_delta_with_or_without_an_account() {
    for recorded in [true, false] {
        counter_replay([recorded; 2], false);
    }
}

#[test]
fn replaying_a_counter_replay_explains_the_same_original_delta() {
    for recorded in [[false, false], [true, true], [false, true], [true, false]] {
        let chained = counter_replay(recorded, true);
        if recorded == [false, false] {
            assert_eq!(chained, counter_replay(recorded, false));
        }
    }
}

fn reapply(home: &Home, commit: CommitId, recorded: bool) -> CommitId {
    use worth_relational::{CommitMeta, Tx};
    use worth_value::Timestamp;
    let mut note = |tx: &mut Tx| {
        tx.note(CommitMeta::new(
            principal(READER),
            Timestamp::from_unix_micros(77),
            "reapply",
        ))
    };
    let account: Option<worth_home::CommitNote<'_>> = if recorded { Some(&mut note) } else { None };
    home.reapply_undone_merge(MAIN, commit, ReplayActor::System, account)
        .unwrap();
    home.branch(MAIN).unwrap().head()
}

fn counter_replay(accounts: [bool; 2], chained: bool) -> CommitId {
    let disk = RamDisk::new();
    let home = open(&disk, schema(), &clock());
    grant(&home, READER, &[Ability::Read], GrantTarget::Scope(SCOPE));
    allow(&home, MAIN);
    let row = home
        .act(MAIN, |tx| {
            let row = tx.create(NODE, 0, SCOPE)?;
            tx.put(row, COUNT, vec![Value::Int(10)])?;
            Ok(row)
        })
        .unwrap()
        .0;
    let source = fork(&home);
    let put = |branch, count| {
        home.act(branch, |tx| tx.put(row, COUNT, vec![Value::Int(count)]))
            .unwrap();
    };
    put(MAIN, 12);
    put(source, 13);
    home.merge_branch(MAIN, source, &MergeOptions::default(), None)
        .unwrap();
    let original = home.branch(MAIN).unwrap().head();
    // The original merge added three to twelve. Both replays add
    // the same delta to fourteen after a local increment.
    home.revert_commit(MAIN, original, ReplayActor::System, None)
        .unwrap();
    put(MAIN, 14);
    let first = reapply(&home, original, accounts[0]);
    let replayed = if chained { first } else { original };
    home.revert_commit(MAIN, replayed, ReplayActor::System, None)
        .unwrap();
    let head = reapply(&home, replayed, accounts[1]);
    let decision = |home: &Home| {
        let view = home.view(MAIN, principal(READER), None).unwrap();
        assert_eq!(
            view.commit_meta().unwrap().and_then(|m| m.replayed_from),
            accounts[1].then_some(replayed)
        );
        let count = view.get(row, COUNT).unwrap().unwrap();
        assert_eq!(count.field(0).unwrap().value(), Some(&Value::Int(17)));
        view.why_merged(row, COUNT).unwrap().unwrap().decision
    };
    let live = decision(&home);
    home.checkpoint().unwrap();
    drop(home);
    let cold = decision(&open(&disk, schema(), &clock()));
    let expected = MergeDecision::AutoLaw(AspectMerge::Counter {
        minimum: 0,
        maximum: 100,
    });
    assert_eq!(
        (live, cold),
        (expected, expected),
        "accounts = {accounts:?}, chained = {chained}"
    );
    head
}

#[test]
fn chained_additive_set_replays_explain_only_the_additions_that_landed() {
    for accounts in [[true, true], [false, true], [true, false], [false, false]] {
        additive_set_replay(accounts, false);
    }
}

#[test]
fn an_unrecorded_replay_can_match_an_earlier_delta_past_a_reverted_replay() {
    additive_set_replay([false, false], true);
}

fn additive_set_replay(accounts: [bool; 2], interleaved: bool) {
    let disk = RamDisk::new();
    let home = open(&disk, schema(), &clock());
    grant(&home, READER, &[Ability::Read], GrantTarget::Scope(SCOPE));
    allow(&home, MAIN);
    let row = home
        .act(MAIN, |tx| {
            let row = tx.create(NODE, 0, SCOPE)?;
            tx.put(row, TAGS, vec![Value::Int(1)])?;
            Ok(row)
        })
        .unwrap()
        .0;
    let source = fork(&home);
    let tags = |values: &[i64]| values.iter().copied().map(Value::Int).collect::<Vec<_>>();
    let put = |branch, values: &[i64]| {
        home.act(branch, |tx| tx.put(row, TAGS, tags(values)))
            .unwrap();
    };
    let read = |home: &Home| home.begin(MAIN, None).unwrap().get(row, TAGS).unwrap();
    home.act(MAIN, |tx| tx.put(row, LOCAL, vec![Value::Int(7)]))
        .unwrap();
    put(source, &[1, 2, 3]);
    home.merge_branch(MAIN, source, &MergeOptions::default(), None)
        .unwrap();
    let original = home.branch(MAIN).unwrap().head();
    home.revert_commit(MAIN, original, ReplayActor::System, None)
        .unwrap();
    put(MAIN, &[1, 2, 4]);
    let first = reapply(&home, original, accounts[0]);
    assert_eq!(read(&home), Some(tags(&[1, 2, 3, 4])));

    // The first replay added only 3. Replaying it must leave 2 absent.
    home.revert_commit(MAIN, first, ReplayActor::System, None)
        .unwrap();
    if interleaved {
        // The nearest replay added only 2, then its change was undone.
        put(MAIN, &[1, 3, 4]);
        let second = reapply(&home, original, false);
        assert_eq!(read(&home), Some(tags(&[1, 2, 3, 4])));
        home.revert_commit(MAIN, second, ReplayActor::System, None)
            .unwrap();
        assert_eq!(read(&home), Some(tags(&[1, 3, 4])));
    }
    put(MAIN, &[1, 4]);
    reapply(&home, first, accounts[1]);
    let decision = |home: &Home| {
        assert_eq!(read(home), Some(tags(&[1, 3, 4])));
        let view = home.view(MAIN, principal(READER), None).unwrap();
        assert_eq!(
            view.commit_meta().unwrap().and_then(|m| m.replayed_from),
            accounts[1].then_some(first)
        );
        view.why_merged(row, TAGS).unwrap().unwrap().decision
    };
    let live = decision(&home);
    home.checkpoint().unwrap();
    drop(home);
    let cold = decision(&open(&disk, schema(), &clock()));
    let expected = MergeDecision::AutoLaw(AspectMerge::AdditiveSet);
    assert_eq!(
        (live, cold),
        (expected, expected),
        "accounts = {accounts:?}"
    );
}
