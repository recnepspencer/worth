//! Replay the condition trace on checkpointed heads. Both the raw output
//! read and a projected field read must follow the same scalar stamp.
use super::*;
use reused_answers::Runs;
use std::sync::atomic::Ordering;
use worth_relational::{settle_unsealed, Outgoing, PageCodec};
use worth_value::{encode_column, InlineBytes};

const PICK: SchemaAspectId = SchemaAspectId::new(51);
const LEFT: SchemaAspectId = SchemaAspectId::new(52);
const RIGHT: SchemaAspectId = SchemaAspectId::new(53);
const LABEL: SchemaAspectId = SchemaAspectId::new(54);
const ACTIVE: SchemaAspectId = SchemaAspectId::new(55);
const SCALAR: SchemaAspectId = SchemaAspectId::new(56);
const FIELD: SchemaAspectId = SchemaAspectId::new(57);
const ROW: SchemaAspectId = SchemaAspectId::new(58);

const RECHECK: SchemaAspectId = SchemaAspectId::new(59);

fn calendar(runs: Runs) -> Schema {
    let writer = DerivedDecl::tracked(ACTIVE, |r, team| {
        let pick = r.get(team, PICK)?.unwrap();
        let operand = if pick[0] == Value::Int(0) {
            LEFT
        } else {
            RIGHT
        };
        let active = r.get(team, operand)?.unwrap()[0] == Value::Int(1);
        if active {
            let score = r.get(team, LABEL)?.unwrap().to_vec();
            r.emit(
                MEMBER,
                InlineBytes::default(),
                vec![(OWNER, vec![Value::Entity(team)]), (SCORE, score)],
            )?;
        }
        Ok(DerivedOutput::Inline(vec![Value::Bool(active)]))
    });
    let scalar = DerivedDecl::tracked(SCALAR, move |r, team| {
        r.get(team, RECHECK)?;
        let result = r.produced(team, ACTIVE)?.unwrap().to_vec();
        runs.fetch_add(1, Ordering::Relaxed);
        Ok(DerivedOutput::Inline(result))
    });
    let field = DerivedDecl::tracked(FIELD, |r, team| {
        Ok(DerivedOutput::Inline(
            r.get(team, ACTIVE)?.unwrap().to_vec(),
        ))
    });
    let row = DerivedDecl::tracked(ROW, |r, team| {
        let score = match r.probe_owned_first(team, SCORE, neighbor(false))? {
            Some(member) => r.get(member, SCORE)?.unwrap().to_vec(),
            None => vec![Value::Int(0)],
        };
        Ok(DerivedOutput::Inline(score))
    });
    let mut schema = members();
    for field in [
        PICK, LEFT, RIGHT, LABEL, ACTIVE, SCALAR, FIELD, ROW, RECHECK,
    ] {
        schema = schema.aspect(AspectDecl::field(field, TEAM, FieldPolicy::Open));
    }
    schema
        .derived(writer.emits(MEMBER).disclosed_emission(MEMBER, OWNER))
        .derived(scalar.observes(Observed::Aspect(ACTIVE), Reach::Settled))
        .derived(field.observes(Observed::Aspect(ACTIVE), Reach::Settled))
        .derived(row.observes(Observed::Index(SCORE), Reach::Settled))
        .build()
        .unwrap()
}

fn trace() -> Vec<[u64; 13]> {
    include_str!("../../../../../proofs/lean/composition/ordered_settlement/OrderedSettlement.lean")
        .split_once("def conditionVector : List (List Nat) := [")
        .unwrap()
        .1
        .split_once("\n]")
        .unwrap()
        .0
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            line.trim()
                .trim_matches(['[', ']', ','])
                .split(',')
                .map(|v| v.trim().parse::<u64>().unwrap())
                .collect::<Vec<_>>()
                .try_into()
                .unwrap()
        })
        .collect()
}

// The journal's reversible replacement contains the same settled columns as
// the head. Inspect those columns after loading their real checkpoint pages.
fn check_wire(root: &DbRoot, stamps: [u64; 4], selector: u64, writer: u64, runs: u64) {
    let head = root.head(MAIN).unwrap();
    let stamp = |clock| Stamp::new(RecoveryEpoch::FIRST, CommitSeq::new(clock << u16::BITS));
    let [old_ex, old_ob, ex, ob] = stamps.map(stamp);
    let Some(delta) = &head.derived_delta else {
        // Pure births retain their inverse only on undo. The next edit
        // checks the birth stamps in its before image.
        if head.clock == 1 {
            return;
        }
        assert_eq!((writer, runs), (0, 0));
        return;
    };
    let entries = delta
        .load()
        .unwrap()
        .wire(&mut Outgoing::new(&root.pages))
        .unwrap();
    let mut checked = [0, 0];
    for (_, (before, after)) in entries {
        let Some((key, part)) = after else { continue };
        let bytes = encode_column(&part).unwrap();
        match key.aspect() {
            ACTIVE => {
                let pair = encode_column(&(ex, ob)).unwrap();
                let pair = &pair.as_bytes()[8..]; // skip the standalone column tag
                assert!(
                    bytes.as_bytes().windows(pair.len()).any(|w| w == pair),
                    "settled stamp pair at {}",
                    head.clock
                );
                if let Some((_, prior)) = before {
                    let old = encode_column(&(old_ex, old_ob)).unwrap();
                    let old = &old.as_bytes()[8..];
                    assert!(encode_column(&prior)
                        .unwrap()
                        .as_bytes()
                        .windows(old.len())
                        .any(|w| w == old));
                }
                checked[0] += 1;
            }
            SCALAR | FIELD => {
                // Last read is the output, followed by the absent child spec.
                let suffix = encode_column(&((ob, selector == 1), false)).unwrap();
                assert!(bytes.as_bytes().ends_with(&suffix.as_bytes()[8..]));
                checked[1] += 1;
            }
            _ => {}
        }
    }
    assert_eq!(checked, [writer, 2 * runs]);
}

#[test]
fn condition_vector_survives_checkpoint_with_both_output_read_paths() {
    let db = Race::new(calendar(Runs::default()));
    db.genesis.pages.activate(&db.store).unwrap();
    let mut root = db.genesis.clone();
    let mut subject = None;
    let mut last = None;
    let edits = trace();
    assert!(!edits.is_empty());
    let counts = || {
        [ACTIVE, SCALAR, FIELD].map(|key| {
            db.schema
                .settlement_stats(key, None)
                .unwrap()
                .counts
                .executions
        })
    };
    for (clock, entry) in (1..).zip(edits) {
        let [pick, left, right, label, old_ex, old_ob, ex, ob, writer, runs, active, row, selector] =
            entry;
        let mut tx = db.begin(&root, clock);
        let team = *subject
            .get_or_insert_with(|| tx.create_owner(TEAM, ScopeKey::named("calendar")).unwrap());
        let next = [pick, left, right, label];
        for (i, field) in [PICK, LEFT, RIGHT, LABEL].into_iter().enumerate() {
            if last
                .as_ref()
                .is_none_or(|prev: &[u64; 4]| prev[i] != next[i])
            {
                tx.put(team, field, vec![Value::Int(next[i] as i64)])
                    .unwrap();
            }
        }
        last = Some(next);
        let before = counts();
        root = ranked_probes::cold(&db.publish(&root, &db.seal(tx), clock));
        let after = counts();
        assert_eq!(
            std::array::from_fn::<_, 3, _>(|i| after[i] - before[i]),
            [writer, runs, runs],
            "step {clock}"
        );
        let mut view = db.begin(&root, clock + 10);
        for field in [ACTIVE, SCALAR, FIELD] {
            assert_eq!(
                view.get(team, field).unwrap().unwrap(),
                [Value::Bool(active == 1)]
            );
        }
        assert_eq!(
            view.get(team, ROW).unwrap().unwrap(),
            [Value::Int(row as i64)]
        );
        check_wire(&root, [old_ex, old_ob, ex, ob], selector, writer, runs);
    }
}

#[test]
fn rehearsal_restates_the_scalar_stamp_even_when_emissions_differ() {
    let runs = Runs::default();
    let db = Race::new(calendar(runs.clone()));
    db.genesis.pages.activate(&db.store).unwrap();
    let mut seed = db.begin(&db.genesis, 1);
    let team = seed
        .create_owner(TEAM, ScopeKey::named("calendar"))
        .unwrap();
    for (field, value) in [(PICK, 0), (LEFT, 1), (LABEL, 5)] {
        seed.put(team, field, vec![Value::Int(value)]).unwrap();
    }
    let root = db.publish(&db.genesis, &db.seal(seed), 1);
    // Split the exact and observed stamps at the receiving head.
    let mut change = db.begin(&root, 2);
    change.put(team, LABEL, vec![Value::Int(8)]).unwrap();
    let base = db.publish(&root, &db.seal(change), 2);
    let draft = |nonce| {
        let mut tx = db.begin(&base, nonce);
        tx.put(team, RECHECK, vec![Value::Int(1)]).unwrap();
        tx
    };
    let mut offered = draft(3);
    offered.put(team, LABEL, vec![Value::Int(9)]).unwrap();
    settle_unsealed(&mut offered, &unbounded(ExecutionRequestPolicy::Serial)).unwrap();
    let mut receiver = draft(4);
    assert!(receiver.offer(offered.rehearsal().unwrap().clone()));
    runs.store(0, Ordering::Relaxed);
    let root = ranked_probes::cold(&db.publish(&base, &db.seal(receiver), 3));
    assert_eq!(runs.load(Ordering::Relaxed), 0);
    let mut change = db.begin(&root, 5);
    assert_eq!(change.get(team, ROW).unwrap().unwrap(), [Value::Int(8)]);
    change.put(team, LABEL, vec![Value::Int(10)]).unwrap();
    let root = db.publish(&root, &db.seal(change), 4);
    assert_eq!(runs.load(Ordering::Relaxed), 0);
    let mut change = db.begin(&root, 6);
    change.put(team, LEFT, vec![Value::Int(0)]).unwrap();
    let root = db.publish(&root, &db.seal(change), 5);
    assert_eq!(runs.load(Ordering::Relaxed), 1);
    assert_eq!(
        db.begin(&root, 7).get(team, SCALAR).unwrap().unwrap(),
        [Value::Bool(false)]
    );
}
