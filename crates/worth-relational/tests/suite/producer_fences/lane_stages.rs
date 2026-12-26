//! One index answers for one owner and for every owner. Each edit of
//! `SpatialPartition.lean` is the first stage of an ordered edit, ahead of
//! both probes: a probe is evaluated again when its own lane saw the room
//! come or go, or when the box of a room it had found moved.
use super::*;
use std::sync::Mutex;
use worth_exec::{issue_root_work, unbounded_budget, uncancellable_token};
use worth_ptree::Aabb;

const MODEL: &str = include_str!("../../../../../proofs/lean/relational/SpatialPartition.lean");
const SITE: TableId = TableId::new(30);
const ROOM: TableId = TableId::new(31);
const ROOM_SITE: SchemaAspectId = SchemaAspectId::new(30);
/// Where the room's cube begins, in tenths.
const START: SchemaAspectId = SchemaAspectId::new(31);
const FLOOR: SchemaAspectId = SchemaAspectId::new(32);
const CUBE: SchemaAspectId = SchemaAspectId::new(33);
const ROOM_AT: u32 = 30;

type Corners = ([f64; 3], [f64; 3]);

fn cube(value: &Value) -> Option<Corners> {
    match value {
        Value::Int(tenths) => {
            let low = f64::from(i32::try_from(*tenths).ok()?) / 10.0;
            Some(([low; 3], [low + 10.0; 3]))
        }
        _ => None,
    }
}

fn schema() -> Schema {
    let open = FieldPolicy::Open;
    let grid = AspectDecl::fields(CUBE, ROOM, &[open; 7])
        .projected_from(Box::new([START, FLOOR]), Some((3, |value, _| cube(value))));
    let project = DerivedDecl::new(CUBE, &[START, FLOOR], |_, inputs| {
        let [Some([start]), Some([floor])] = inputs else {
            return Ok(DerivedOutput::Absent);
        };
        let (low, high) = cube(start).expect("a start");
        let cover = Aabb::quantize(low, high).expect("finite corners");
        let cells = cover.min().into_iter().chain(cover.max()).map(Value::Int);
        Ok(DerivedOutput::Inline(
            cells.chain([floor.clone()]).collect(),
        ))
    });
    Schema::builder()
        .table(SITE)
        .table(ROOM)
        .relation(RelationDecl::new(ROOM_AT, ROOM, SITE).laws(&[
            GraphLaw::Cardinality {
                max_out: Some(1),
                max_in: None,
            },
            GraphLaw::SamePartition,
        ]))
        .policy(RebacPolicy::new().inherit_through(RelationKind::new(ROOM_AT)))
        .disclosed_with(ROOM, SITE, ROOM_AT)
        .aspect(AspectDecl::field(ROOM_SITE, ROOM, open))
        .aspect(AspectDecl::field(START, ROOM, open))
        .aspect(AspectDecl::field(FLOOR, ROOM, open))
        .aspect(grid)
        .derived(project)
        .index(IndexDecl::Spatial { aspect: CUBE })
        .partition_index(CUBE, ROOM_SITE)
        .build()
        .unwrap()
}

/// The number lists of the Lean definition `name`, split at `open`.
fn lists<const N: usize>(name: &str, open: char) -> Vec<[u64; N]> {
    let start = MODEL.find(&format!("def {name} ")).expect("a definition");
    let body = MODEL[start..].replace("\r\n", "\n");
    let body = &body[body.find(":=").expect("a body")..];
    let body = &body[body.find('[').expect("a list") + 1..body.find("]\n\n").expect("an end")];
    let numbers = |list: &str| {
        let digits = list.split(|c: char| !c.is_ascii_digit());
        let numbers = digits.filter(|text| !text.is_empty());
        numbers
            .map(|text| text.parse().unwrap())
            .collect::<Vec<_>>()
    };
    let lists = body.split(open).skip(1);
    lists
        .map(|list| numbers(list).try_into().unwrap())
        .collect()
}

#[test]
fn a_new_owner_reruns_the_owners_probe_and_not_the_probe_of_every_owner() {
    let edits = lists::<3>("laneEdits", '(');
    let answers = lists::<4>("laneVector", '[');
    assert_eq!((edits.len(), answers.len()), (8, 8));
    let db = Race::new(schema());
    let room = EntityId::new(ROOM, 1, 0);
    let site = |n| EntityId::new(SITE, n, 0);
    let scope = ScopeKey::__from_raw_storage(1);
    let base = db.seeded(scope, |tx| {
        for n in 1..=2 {
            tx.insert(site(n), n, scope).unwrap();
        }
        tx.insert(room, 1, scope).unwrap();
        tx.relate(ROOM_AT, room, site(1)).unwrap();
        tx.put(room, ROOM_SITE, vec![Value::Entity(site(1))])
            .unwrap();
    });
    // Never committed, so the room may change hands without its edge.
    let mut tx = db.begin_as(actor(), &base, 2);
    let query = || {
        let asked = cube(&Value::Int(0)).unwrap();
        let cover = Aabb::quantize(asked.0, asked.1).unwrap();
        let floor = Value::UInt(1).ordered_key().unwrap();
        IndexQuery::Overlap(cover, asked, floor)
    };
    let workers = ExecutionRequestPolicy::Automatic(3.try_into().unwrap());
    let work = issue_root_work(workers, unbounded_budget(), uncancellable_token());
    let mut before = ([0; 2], 0);
    for (edit @ [owner, floor, start], [one, any, wake_one, wake_any]) in
        edits.into_iter().zip(answers)
    {
        let runs = Mutex::new([0; 2]);
        let mut counts = [0; 2];
        tx.edit_fields(
            &work,
            &[None, Some(0), Some(1)],
            |_, mut view, &lane: &Option<usize>| {
                let Some(lane) = lane else {
                    return Ok(None);
                };
                runs.lock().unwrap()[lane] += 1;
                let owner = (lane == 0).then(|| site(1));
                let found = view.probe(CUBE, query(), owner)?;
                Ok::<_, Error>(Some((lane, found.len() as u64)))
            },
            |mut stage, answer| {
                if let Some((lane, count)) = answer {
                    counts[lane] = count;
                    return Ok(());
                }
                if owner == 0 {
                    return stage.remove(room, START);
                }
                stage.put(room, ROOM_SITE, vec![Value::Entity(site(owner))])?;
                stage.put(room, FLOOR, vec![Value::UInt(floor)])?;
                let start = i64::try_from(start).unwrap();
                stage.put(room, START, vec![Value::Int(start)])
            },
        )
        .unwrap();
        // Each probe ran once ahead of the edit.
        let woken = runs.into_inner().unwrap().map(|n: u64| n - 1);
        assert_eq!(counts, [one, any], "{edit:?}");
        let (found, stood) = before;
        for (lane, wake) in [wake_one, wake_any].into_iter().enumerate() {
            // The exact test of a found room reads its box, which moved.
            let reread = found[lane] == 1 && start != stood;
            assert_eq!(woken[lane], u64::from(wake == 1 || reread), "{edit:?}");
        }
        before = (counts, start);
    }
}
