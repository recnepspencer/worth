//! `rangeReplacementVector` of `proofs/lean/WorthSignal/WorthSignal.lean`
//! through the paged reverse edges of a branch head. A ranked output that
//! reads every earlier rank holds one range from the first rank up to its
//! own, so its rank is the range's high bound.
use super::*;
use std::collections::BTreeSet;
use std::sync::Mutex;

const MODEL: &str = include_str!("../../../../../proofs/lean/WorthSignal/WorthSignal.lean");
/// Two outputs of one member, neighbours in one reader block.
const FIRST: SchemaAspectId = SchemaAspectId::new(26);
const SECOND: SchemaAspectId = SchemaAspectId::new(27);
/// Which of the two outputs read: `[first, second]`.
const READS: SchemaAspectId = SchemaAspectId::new(28);

type Ran = Arc<Mutex<BTreeSet<(EntityId, SchemaAspectId)>>>;

fn vector() -> Vec<Vec<u64>> {
    let start = MODEL.find("def rangeReplacementVector").unwrap();
    let body: String = MODEL[start..]
        .lines()
        .take_while(|line| !line.is_empty())
        .collect();
    let body = body.split(":=").nth(1).unwrap().trim();
    let inner = body.strip_prefix('[').unwrap().strip_suffix(']').unwrap();
    let lists = inner.split('[').skip(1);
    lists
        .map(|list| {
            let digits = list.split(|c: char| !c.is_ascii_digit());
            digits.filter_map(|n| n.parse().ok()).collect()
        })
        .collect()
}

fn schema(ran: &Ran) -> Schema {
    let (field, posting) = DerivedDecl::rank_index(MEMBER, RANK, FieldPolicy::Open);
    let mut builder = members()
        .aspect(field)
        .derived(posting.footprint(RANK, |cell| {
            let [Value::UInt(rank)] = cell else { panic!() };
            Ok(worth_value::Footprint::Keys(vec![*rank]).into())
        }))
        .aspect(AspectDecl::field(RANK, MEMBER, FieldPolicy::Open))
        .aspect(AspectDecl::fields(READS, MEMBER, &[FieldPolicy::Open; 2]));
    for (at, output) in [FIRST, SECOND].into_iter().enumerate() {
        let ran = ran.clone();
        let count = DerivedDecl::tracked(output, move |reads, id| {
            let switches = reads.get(id, READS)?;
            if !matches!(switches.as_deref(), Some(on) if on[at] == Value::Bool(true)) {
                return Ok(DerivedOutput::Absent);
            }
            ran.lock().unwrap().insert((id, output));
            let earlier = reads.earlier()?.len() as u64;
            Ok(DerivedOutput::Inline(vec![Value::UInt(earlier)]))
        });
        builder = builder
            .aspect(AspectDecl::field(output, MEMBER, FieldPolicy::Open))
            .derived(count.ranked(RANK, OWNER));
    }
    builder.build().unwrap()
}

#[test]
fn a_shrunk_or_dropped_range_wakes_only_the_readers_the_model_keeps() {
    let ran = Ran::default();
    let db = Race::new(schema(&ran));
    let member = |tx: &mut Tx, team, rank: u64, on: [bool; 2]| {
        let id = tx.create_child(MEMBER, team).unwrap();
        tx.put(id, OWNER, vec![Value::Entity(team)]).unwrap();
        tx.put(id, RANK, vec![Value::UInt(rank)]).unwrap();
        tx.put(id, READS, on.map(Value::Bool).to_vec()).unwrap();
        id
    };
    let mut tx = db.begin(&db.genesis, 1);
    let team = tx
        .create_owner(TEAM, ScopeKey::__from_raw_storage(1))
        .unwrap();
    // Readers 1 and 2 of the model, then its reader 3, up to rows 30 and 31.
    let pair = member(&mut tx, team, 31, [true, true]);
    let other = member(&mut tx, team, 32, [true, false]);
    // Enough outputs elsewhere that no commit loads a whole small partition.
    let apart = tx
        .create_owner(TEAM, ScopeKey::__from_raw_storage(1))
        .unwrap();
    for rank in 1..4 {
        member(&mut tx, apart, rank, [false, false]);
    }
    let mut root = db.publish(&db.genesis, &db.seal(tx), 1);
    let readers = [(pair, FIRST), (pair, SECOND), (other, FIRST)];

    /// What the next commit does to the ranges.
    type Edit = Box<dyn Fn(&mut Tx)>;
    let steps: [Option<Edit>; 4] = [
        None,
        Some(Box::new(move |tx| {
            tx.put(pair, RANK, vec![Value::UInt(16)]).unwrap()
        })),
        Some(Box::new(move |tx| {
            let on = [true, false].map(Value::Bool).to_vec();
            tx.put(pair, READS, on).unwrap()
        })),
        Some(Box::new(move |tx| tx.remove(other, READS).unwrap())),
    ];
    let mut observed = Vec::new();
    for (step, edit) in (2..).zip(steps) {
        if let Some(edit) = edit {
            let mut tx = db.begin(&root, step);
            edit(&mut tx);
            root = db.publish(&root, &db.seal(tx), step);
        }
        // A row at `rank` enters on top of this head, and nothing keeps it.
        let probe = |rank| {
            ran.lock().unwrap().clear();
            let mut tx = db.begin(&root, 100);
            member(&mut tx, team, rank, [false, false]);
            let loaded = db.seal(tx).take_details().0.loaded_targets;
            (loaded, std::mem::take(&mut *ran.lock().unwrap()))
        };
        let (idle, none) = probe(99);
        assert!(idle == 0 && none.is_empty());
        for rank in [12, 20] {
            let (loaded, woken) = probe(rank);
            let woken: Vec<u64> = (1..)
                .zip(readers)
                .filter_map(|(n, reader)| woken.contains(&reader).then_some(n))
                .collect();
            // Reader 3 also brings the output that ranks the pair, which its
            // own range covers. A range the store failed to shrink or drop
            // would bring its reader too, only to find its reads unchanged.
            let ranked = u64::from(woken.contains(&3));
            assert_eq!(
                loaded,
                woken.len() as u64 + ranked,
                "step {step} row {rank}"
            );
            observed.push(woken);
        }
    }
    assert_eq!(observed, vector());
}
