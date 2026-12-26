//! The vector of `CombinedFence.lean` replayed at publication: a box moves
//! by float steps after a transaction probed, and the commit is refused
//! whenever the coarse answer or a candidate's own box is no longer the one
//! it read.
use super::*;
use worth_authz::{Ability, Audience, Grant, GrantTarget, Rights};
use worth_exec::{issue_root_work, unbounded_budget, uncancellable_token};
use worth_id::EntityId;
use worth_ptree::Aabb;

const MODEL: &str =
    include_str!("../../../../../proofs/lean/composition/indexed_disclosure/CombinedFence.lean");
const SITE: TableId = TableId::new(30);
const ROW: TableId = TableId::new(31);
const ROW_SITE: SchemaAspectId = SchemaAspectId::new(30);
/// The float steps above ten where the row's box begins.
const STEPS: SchemaAspectId = SchemaAspectId::new(31);
const CUBE: SchemaAspectId = SchemaAspectId::new(32);
const ROW_AT: u32 = 30;
const ACTOR: EntityId = EntityId::new(TableId::new(33), 1, 0);

type Corners = ([f64; 3], [f64; 3]);

fn above_ten(steps: u64) -> Corners {
    ([f64::from_bits(10_f64.to_bits() + steps); 3], [12.0; 3])
}

fn cover((low, high): Corners) -> Aabb {
    Aabb::quantize(low, high).unwrap()
}

fn bounds(value: &Value) -> Option<Corners> {
    match value {
        Value::UInt(steps) => Some(above_ten(*steps)),
        _ => None,
    }
}

fn schema() -> Schema {
    let open = FieldPolicy::Open;
    let grid = AspectDecl::fields(CUBE, ROW, &[open; 6])
        .projected_from(Box::new([STEPS]), Some((3, |value, _| bounds(value))));
    let project = DerivedDecl::new(CUBE, &[STEPS], |_, inputs| {
        let [Some([steps])] = inputs else {
            return Ok(DerivedOutput::Absent);
        };
        let cover = cover(bounds(steps).expect("a step count"));
        let cells = cover.min().into_iter().chain(cover.max());
        Ok(DerivedOutput::Inline(cells.map(Value::Int).collect()))
    });
    let laws = [
        GraphLaw::Cardinality {
            max_out: Some(1),
            max_in: None,
        },
        GraphLaw::SamePartition,
    ];
    Schema::builder()
        .table(SITE)
        .table(ROW)
        .relation(RelationDecl::new(ROW_AT, ROW, SITE).laws(&laws))
        .policy(RebacPolicy::new().inherit_through(RelationKind::new(ROW_AT)))
        .disclosed_with(ROW, SITE, ROW_AT)
        .aspect(AspectDecl::field(ROW_SITE, ROW, open))
        .aspect(AspectDecl::field(STEPS, ROW, open))
        .aspect(grid)
        .derived(project)
        .index(IndexDecl::Spatial { aspect: CUBE })
        .partition_index(CUBE, ROW_SITE)
        .build()
        .unwrap()
}

/// The model's moves: five numbers, two verdicts and two counts each.
fn moves() -> Vec<([u64; 5], [bool; 2], [u64; 2])> {
    let start = MODEL.find("def fenceVector ").expect("a definition");
    let body = &MODEL[start..];
    let body = &body[..body.find("\n]").expect("an end")];
    let entry = |text: &str| {
        let fields: Vec<_> = text[..text.find('⟩').expect("closed")]
            .split(", ")
            .collect();
        let number = |at: usize| fields[at].parse().expect("a number");
        let flag = |at: usize| fields[at].parse().expect("a flag");
        (
            [0, 1, 2, 3, 4].map(number),
            [flag(5), flag(6)],
            [number(7), number(8)],
        )
    };
    body.split('⟨').skip(1).map(entry).collect()
}

fn place(tx: &mut Tx, row: EntityId, site: u64, steps: u64) {
    let owner = EntityId::new(SITE, site, 0);
    tx.insert(row, site, ScopeKey::__from_raw_storage(1))
        .unwrap();
    tx.relate(ROW_AT, row, owner).unwrap();
    tx.put(row, ROW_SITE, vec![Value::Entity(owner)]).unwrap();
    tx.put(row, STEPS, vec![Value::UInt(steps)]).unwrap();
}

const ASKED: Corners = ([0.0; 3], [10.0; 3]);

/// How many rows the exact probe answers.
fn probe(tx: &mut Tx, lane: u64) -> u64 {
    let query = IndexQuery::Overlap(cover(ASKED), ASKED, Vec::new());
    let owner = (lane != 0).then(|| EntityId::new(SITE, lane, 0));
    let token = uncancellable_token();
    let work = issue_root_work(ExecutionRequestPolicy::Serial, unbounded_budget(), token);
    let mut hits = 0;
    tx.edit_fields(
        &work,
        &[()],
        |_, mut view, ()| view.probe(CUBE, query.clone(), owner),
        |_, found| {
            hits = found.len() as u64;
            Ok::<_, Error>(())
        },
    )
    .unwrap();
    hits
}

#[test]
fn a_commit_that_moved_a_candidate_is_refused_even_when_its_ids_agree() {
    let moves = moves();
    assert_eq!(moves.len(), 10, "the model's moves were not all parsed");
    let row = EntityId::new(ROW, 1, 0);
    let db = Race::new(schema());
    let begin = |root: &Arc<DbRoot>| {
        let pass = admit::<ActOp>(&db.admission).unwrap();
        let fence = Fence::SessionThenPublication;
        let holder = Holder::admit(&db.admission, Role::Session, fence).unwrap();
        let actor = Audience::new(ACTOR, MAIN, worth_value::Timestamp::UNIX_EPOCH);
        let (schema, holder) = (db.schema.clone(), (holder, &db.pins));
        Tx::new(schema, root.clone(), MAIN, Some(actor), (&pass, 9), holder).unwrap()
    };
    let scope = ScopeKey::__from_raw_storage(1);
    for ([lane, site, steps, new_site, new_steps], [same, held], [before, after]) in moves {
        let case = format!("lane {lane}: {site}+{steps} to {new_site}+{new_steps}");
        let mut seed = db.begin(&db.genesis, 1);
        for site in 1..=2 {
            seed.insert(EntityId::new(SITE, site, 0), site, scope)
                .unwrap();
        }
        seed.set_principal(ACTOR, true).unwrap();
        for (slot, target, rights) in [
            (1, GrantTarget::Scope(scope), Rights::of(&[Ability::Read])),
            (2, GrantTarget::Branch(MAIN), Rights::BRANCH_LIFECYCLE),
        ] {
            let grant = EntityId::new(TableId::new(34), slot, 0);
            seed.grant(&Grant::allow(grant, ACTOR, rights, target))
                .unwrap();
        }
        place(&mut seed, row, site, steps);
        let base = db.publish(&db.genesis, &db.seal(seed), 1);
        let mut waiting = begin(&base);
        let hits = probe(&mut waiting, lane);
        let waiting = db.seal(waiting);
        let mut racing = db.begin(&base, 3);
        if site == new_site {
            racing
                .put(row, STEPS, vec![Value::UInt(new_steps)])
                .unwrap();
        } else {
            racing.delete(row).unwrap();
            place(&mut racing, row, new_site, new_steps);
        }
        let head = db.publish(&base, &db.seal(racing), 2);
        let new_hits = probe(&mut begin(&head), lane);
        assert_eq!([hits, new_hits], [before, after], "{case}");
        // A raw grid probe is always of the whole index.
        let coarse = |root| begin(root).spatial(CUBE, &cover(ASKED)).unwrap();
        assert!(
            lane != 0 || (coarse(&base) == coarse(&head)) == same,
            "{case}"
        );
        let admitted = waiting.admit_on_root(&head, None);
        if !held {
            assert!(
                matches!(
                    admitted,
                    Err(Error::Conflict(ConflictReason::ReadSetChanged))
                ),
                "{case}"
            );
        } else if site == new_site {
            assert!(admitted.is_ok(), "{case}");
        }
    }
}
