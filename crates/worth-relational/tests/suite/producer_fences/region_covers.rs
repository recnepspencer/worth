//! The vector of `RegionCover.lean` replayed over an index of watched
//! regions deep enough to prune: a commit runs exactly the producers whose
//! box or stabbing probe the moved row entered or left.
use super::*;
use std::collections::BTreeMap;
use std::sync::Mutex;
use worth_id::EntityId;
use worth_ptree::Aabb;

const MODEL: &str = include_str!("../../../../../proofs/lean/relational/RegionCover.lean");
const SITE: TableId = TableId::new(30);
const ROW: TableId = TableId::new(31);
const WATCH: TableId = TableId::new(32);
const ROW_SITE: SchemaAspectId = SchemaAspectId::new(30);
const LOW: SchemaAspectId = SchemaAspectId::new(31);
const CUBE: SchemaAspectId = SchemaAspectId::new(32);
const SPAN: SchemaAspectId = SchemaAspectId::new(33);
const NUMBER: SchemaAspectId = SchemaAspectId::new(34);
const FOUND: SchemaAspectId = SchemaAspectId::new(35);
const ROW_AT: u32 = 30;
const WATCH_AT: u32 = 31;

/// The number lists of the Lean definition `name`, one per bracket pair.
fn lists(name: &str, open: char, close: char) -> Vec<Vec<u64>> {
    let start = MODEL.find(&format!("def {name} ")).expect("a definition");
    let body = MODEL[start..].replace("\r\n", "\n");
    let body = &body[body.find(":=").expect("a body") + 2..];
    let body = &body[body.find('[').expect("a list") + 1..body.find("]\n\n").expect("an end")];
    let number = |text: &str| text.trim().parse().expect("a number");
    body.split(open)
        .skip(1)
        .map(|list| &list[..list.find(close).expect("a closed list")])
        .map(|list| {
            let entries = list.split(',').filter(|text| !text.trim().is_empty());
            entries.map(number).collect()
        })
        .collect()
}

fn cube(low: f64, high: f64) -> (Aabb, ([f64; 3], [f64; 3])) {
    let corners = ([low; 3], [high; 3]);
    (Aabb::quantize(corners.0, corners.1).unwrap(), corners)
}

fn schema(watched: Vec<Vec<u64>>, ran: Arc<Mutex<Vec<u64>>>) -> Schema {
    let open = FieldPolicy::Open;
    let grid = AspectDecl::fields(CUBE, ROW, &[open; 6]).projected_from(
        Box::new([LOW]),
        Some((3, |value, _| {
            let Value::Int(low) = value else { return None };
            let low = f64::from(i32::try_from(*low).ok()?);
            Some(([low; 3], [low + 1.0; 3]))
        })),
    );
    let project = DerivedDecl::new(CUBE, &[LOW], |_, inputs| {
        let [Some([Value::Int(low)])] = inputs else {
            return Ok(DerivedOutput::Absent);
        };
        let cover = cube(*low as f64, *low as f64 + 1.0).0;
        let cells = cover.min().into_iter().chain(cover.max());
        Ok(DerivedOutput::Inline(cells.map(Value::Int).collect()))
    });
    let found = DerivedDecl::tracked(FOUND, move |reads, watch| {
        let number = reads.get(watch, NUMBER)?;
        let Some([Value::UInt(number)]) = number.as_deref() else {
            return Ok(DerivedOutput::Absent);
        };
        ran.lock().unwrap().push(*number);
        let &[kind, site, low, high] = &watched[*number as usize][..] else {
            panic!("a watched region has four numbers");
        };
        let (aspect, query) = if kind == 0 {
            let (cover, corners) = cube(low as f64, high as f64);
            (CUBE, IndexQuery::Overlap(cover, corners, Vec::new()))
        } else {
            (SPAN, IndexQuery::Stab(Value::Int(low as i64)))
        };
        let hits = reads.probe_owned(EntityId::new(SITE, site, 0), aspect, query)?;
        Ok(DerivedOutput::Inline(vec![Value::UInt(hits.len() as u64)]))
    });
    let laws = [
        GraphLaw::Cardinality {
            max_out: Some(1),
            max_in: None,
        },
        GraphLaw::SamePartition,
    ];
    let policy = [ROW_AT, WATCH_AT]
        .into_iter()
        .fold(RebacPolicy::new(), |policy, via| {
            policy.inherit_through(RelationKind::new(via))
        });
    Schema::builder()
        .table(SITE)
        .table(ROW)
        .table(WATCH)
        .relation(RelationDecl::new(ROW_AT, ROW, SITE).laws(&laws))
        .relation(RelationDecl::new(WATCH_AT, WATCH, SITE).laws(&laws))
        .policy(policy)
        .disclosed_with(ROW, SITE, ROW_AT)
        .disclosed_with(WATCH, SITE, WATCH_AT)
        .aspect(AspectDecl::field(ROW_SITE, ROW, open))
        .aspect(AspectDecl::field(LOW, ROW, open))
        .aspect(AspectDecl::fields(SPAN, ROW, &[open; 2]))
        .aspect(grid)
        .derived(project)
        .index(IndexDecl::Spatial { aspect: CUBE })
        .partition_index(CUBE, ROW_SITE)
        .index(IndexDecl::Interval {
            aspect: SPAN,
            low: 0,
            high: 1,
        })
        .partition_index(SPAN, ROW_SITE)
        .aspect(AspectDecl::field(NUMBER, WATCH, open))
        .aspect(AspectDecl::field(FOUND, WATCH, open))
        .derived(found.reads_authored_indexes())
        .build()
        .unwrap()
}

#[test]
fn a_moved_row_runs_exactly_the_producers_the_model_crosses() {
    let watched = lists("watched", '(', ')');
    assert_eq!(watched.len(), 42, "the model's regions were not all parsed");
    let ran = Arc::new(Mutex::new(Vec::new()));
    let db = Race::new(schema(watched.clone(), ran.clone()));
    let scope = ScopeKey::__from_raw_storage(1);
    let sites = [1, 2].map(|site| EntityId::new(SITE, site, 0));
    let mut seed = db.begin(&db.genesis, 1);
    for (cluster, site) in (1..).zip(sites) {
        seed.insert(site, cluster, scope).unwrap();
    }
    for (number, region) in (0..).zip(&watched) {
        let site = sites[region[1] as usize - 1];
        let watch = seed.create_child(WATCH, site).unwrap();
        seed.put(watch, NUMBER, vec![Value::UInt(number)]).unwrap();
    }
    let mut root = db.publish(&db.genesis, &db.seal(seed), 1);
    ran.lock().unwrap().clear();
    let moves = lists("moves", '(', ')');
    let crossed = lists("crossed", '[', ']');
    assert_eq!((moves.len(), crossed.len()), (9, 9));
    let row = EntityId::new(ROW, 1, 0);
    let mut at = 0;
    for (step, (place, expected)) in (2..).zip(moves.iter().zip(crossed)) {
        let &[site, low] = &place[..] else {
            panic!("a move names a site and a low end");
        };
        let mut tx = db.begin(&root, step);
        if at != 0 && at != site {
            tx.delete(row).unwrap();
        }
        if site != 0 {
            let owner = sites[site as usize - 1];
            if at != site {
                tx.insert(row, site, scope).unwrap();
                tx.relate(ROW_AT, row, owner).unwrap();
                tx.put(row, ROW_SITE, vec![Value::Entity(owner)]).unwrap();
            }
            let low = low as i64;
            tx.put(row, LOW, vec![Value::Int(low)]).unwrap();
            tx.put(row, SPAN, vec![Value::Int(low), Value::Int(low + 1)])
                .unwrap();
        }
        root = db.publish(&root, &db.seal(tx), step);
        let mut runs: BTreeMap<u64, usize> = BTreeMap::new();
        for number in std::mem::take(&mut *ran.lock().unwrap()) {
            *runs.entry(number).or_default() += 1;
        }
        assert!(runs.values().all(|runs| *runs == 1), "{place:?}: {runs:?}");
        assert_eq!(runs.into_keys().collect::<Vec<_>>(), expected, "{place:?}");
        at = site;
    }
}
