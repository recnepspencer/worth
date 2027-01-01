//! Warm vs post-checkpoint settlement equivalence over 500 derived nodes,
//! spatial regions, settled pairs, and empty footprint bindings, plus Lean
//! conformance vector replay for `PostCheckpointEquivalence.lean`.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use worth_query_decl::lowering::*;
use worth_query_decl::*;
use worth_query_host::{
    Draft, Error, Grant, GrantTarget, Home, HomeId, Session, SnapshotRead, MAIN,
};
use worth_query_open::{CursorKey, HomeConfig, ManualClock, RamDisk, RamMedia};
use worth_query_ops::{OpsReadExt, PairQuery};

mod lean_vector;

const SCOPE_A: ScopeKey = ScopeKey::__from_raw_storage(0xA101);
const SCOPE_B: ScopeKey = ScopeKey::__from_raw_storage(0xB202);
const OWNER: &[Ability] = &[
    Ability::Read,
    Ability::ReadSensitive,
    Ability::Write,
    Ability::Merge,
    Ability::Delete,
];

#[derive(WorthEntity)]
#[worth(name = "equiv.part")]
pub struct EquivPart {
    pub area: SpatialBox<3>,
    pub load: i64,
    #[worth(sensitive)]
    pub cost: i64,
    #[worth(derived = "load * 2")]
    pub doubled: i64,
}

#[derive(WorthProducer)]
#[worth(name = "equiv.quad", subject = EquivPart, output = i64, reads(EquivPart::LOAD))]
pub struct QuadLoad;

#[derive(WorthIndex)]
#[worth(name = "equiv.areas", on = EquivPart, spatial(area))]
pub struct EquivAreas;

#[derive(WorthSettledRow)]
#[worth(name = "equiv.clash", key(left, right), witnessed_by(left, right))]
pub struct EquivClash {
    pub left: EntityRef<EquivPart>,
    pub right: EntityRef<EquivPart>,
    pub combined_load: i64,
    #[worth(sensitive)]
    pub joint_cost: Detailed<i64, NoRefusal>,
}

#[derive(worth_query_decl::WorthReads)]
#[worth(reads(EquivPart::COST))]
pub struct CheckClashDetail;

#[derive(WorthPairProducer)]
#[worth(
    name = "equiv.check_clash",
    left = EquivAreas,
    right = EquivAreas,
    row = EquivClash,
    pad = 0.5,
    reads(EquivPart::LOAD, EquivPart::AREA),
    detail = CheckClashDetail
)]
pub struct CheckClash;

#[derive(WorthEntity)]
#[worth(name = "equiv.route")]
pub struct EquivRoute {
    pub label: u64,
}

/// A ranked step of a route. No test here inserts one, so the footprint its
/// producer declares is bound while it holds no layer.
#[derive(WorthEntity)]
#[worth(name = "equiv.step", disclosed_with = EquivRoute)]
pub struct EquivStep {
    pub route: EntityRef<EquivRoute>,
    pub position: u64,
}

#[derive(WorthProducer)]
#[worth(name = "equiv.order", subject = EquivStep, output = u64, rank = EquivStep::POSITION, owner = EquivStep::ROUTE, reads(EquivStep::POSITION))]
pub struct StepOrder;

#[derive(Clone, Copy, WorthBinaryValue)]
#[worth(name = "equiv.placed")]
pub struct PlacedPart {
    pub scope_b: bool,
    pub at: CanonicalF64,
    pub load: i64,
    pub cost: i64,
}

#[worth_query_host::action(name = "equiv.seed_500", writes(EquivPart))]
pub fn seed_five_hundred(
    d: &mut Draft<'_, EquivProgram, SeedFiveHundred>,
) -> Result<worth_query_decl::BoundedVec<EntityRef<EquivPart>, 65536>, Error> {
    let mut ids = Vec::with_capacity(250);
    for i in 0..250usize {
        let scope = if i % 2 == 0 { SCOPE_A } else { SCOPE_B };
        let x = if i < 20 {
            (i / 2) as f64 * 10.0
        } else {
            (i as f64) * 10.0
        };
        let id = d.in_scope(scope).insert(EquivPart {
            area: box_at(x, 0.0, 0.0, 1.0),
            load: i as i64 + 1,
            cost: (i as i64) * 3,
            doubled: 0,
        })?;
        ids.push(id);
    }
    Ok(worth_query_decl::BoundedVec::new(ids)?)
}

#[worth_query_host::action(name = "equiv.seed_placed", writes(EquivPart))]
pub fn seed_placed(
    d: &mut Draft<'_, EquivProgram, SeedPlaced>,
    placed: BoundedVec<PlacedPart, 16>,
) -> Result<worth_query_decl::BoundedVec<EntityRef<EquivPart>, 65536>, Error> {
    let rows = (|| -> Result<Vec<EntityRef<EquivPart>>, Error> {
        placed
            .as_slice()
            .iter()
            .map(|p| {
                let scope = if p.scope_b { SCOPE_B } else { SCOPE_A };
                d.in_scope(scope).insert(EquivPart {
                    area: box_at(p.at.to_f64(), 0.0, 0.0, 1.0),
                    load: p.load,
                    cost: p.cost,
                    doubled: 0,
                })
            })
            .collect()
    })()?;
    Ok(worth_query_decl::BoundedVec::new(rows)?)
}

#[worth_query_host::action(name = "equiv.mutate_500", writes(EquivPart))]
pub fn mutate_five_hundred(
    d: &mut Draft<'_, EquivProgram, MutateFiveHundred>,
    a: EntityRef<EquivPart>,
    b: EntityRef<EquivPart>,
    c: EntityRef<EquivPart>,
) -> Result<(), Error> {
    d.set(a, EquivPart::LOAD, 777)?;
    d.set(b, EquivPart::AREA, box_at(10.0, 0.0, 0.0, 1.0))?;
    d.set(c, EquivPart::LOAD, 999)
}

#[worth_query_host::action(name = "equiv.commit_lean", writes(EquivPart))]
pub fn commit_lean(
    d: &mut Draft<'_, EquivProgram, CommitLean>,
    edited: EntityRef<EquivPart>,
    leaving: EntityRef<EquivPart>,
    entering: EntityRef<EquivPart>,
    away: SpatialBox<3>,
    there: SpatialBox<3>,
) -> Result<(), Error> {
    d.set(edited, EquivPart::LOAD, 5)?;
    d.set(leaving, EquivPart::AREA, away)?;
    d.set(entering, EquivPart::AREA, there)
}

worth_program! {
    pub struct EquivProgram;
    name: "equiv.program",

    declare: [
        CheckClash, EquivAreas, EquivPart, EquivRoute, EquivStep, EquivClash,
        QuadLoad, StepOrder, SeedFiveHundred, SeedPlaced, MutateFiveHundred, CommitLean,
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn box_at(x: f64, y: f64, z: f64, size: f64) -> SpatialBox<3> {
    SpatialBox::new([x, y, z], [x + size, y + size, z + size]).unwrap()
}

fn open_equiv(
    disk: &RamDisk,
    quad_runs: Arc<Mutex<Vec<EntityId>>>,
    pair_runs: Arc<Mutex<Vec<(EntityId, EntityId)>>>,
) -> Home<EquivProgram> {
    let config = HomeConfig::new(
        HomeId::from_bytes([0xE1; 16]),
        Arc::new(ManualClock::new(Timestamp::from_unix_micros(100_000))),
        CursorKey::new([0xE2; 32]),
    )
    .birth_key(super::paired_key());
    worth_query_open::HomeBuilder::<EquivProgram>::new(RamMedia::new(disk), config)
        .bind_footprint(EquivStep::POSITION, 1, |at| Footprint::Keys(vec![at]))
        .bind_producer::<StepOrder>(|reads, id| Ok(reads.read_field(id, EquivStep::POSITION)?))
        .bind_producer::<QuadLoad>(move |reads, id| {
            quad_runs.lock().unwrap().push(id.id());
            let load = reads.read_field(id, EquivPart::LOAD)?;
            Ok(load * 4)
        })
        .bind_pair_producer::<CheckClash>(
            move |reads, left, right| {
                pair_runs.lock().unwrap().push((left.id(), right.id()));
                let _ = reads.read_field(left, EquivPart::AREA)?;
                let _ = reads.read_field(right, EquivPart::AREA)?;
                let a = reads.read_field(left, EquivPart::LOAD)?;
                let b = reads.read_field(right, EquivPart::LOAD)?;
                Ok(Some(EquivClashOpen {
                    combined_load: a + b,
                }))
            },
            Box::new(move |reads, left, right, open| {
                let a = reads.read_field(left, EquivPart::COST)?;
                let b = reads.read_field(right, EquivPart::COST)?;
                Ok(open.combined_load + a + b)
            }),
        )
        .open()
        .unwrap()
        .0
}

fn grant_user(
    home: &Home<EquivProgram>,
    label: &str,
    abilities: &[Ability],
    scopes: &[ScopeKey],
) -> (EntityId, Session<EquivProgram>) {
    let who = home
        .govern(|tx| tx.set_principal(label.as_bytes(), true))
        .unwrap()
        .0;
    let mut branch_rights = abilities.to_vec();
    branch_rights.push(Ability::Enter);
    if abilities.contains(&Ability::Read) {
        branch_rights.push(Ability::Fork);
    }
    if abilities.contains(&Ability::Write) {
        branch_rights.push(Ability::Commit);
    }
    let bid = worth_query_host::grant_named(format!("{label}@main").as_bytes());
    home.govern(|tx| {
        tx.grant(&Grant::allow(
            bid,
            who,
            Rights::of(&branch_rights),
            GrantTarget::Branch(MAIN),
        ))
    })
    .unwrap();
    for (idx, &scope) in scopes.iter().enumerate() {
        let sid = worth_query_host::grant_named(format!("{label}@scope{idx}").as_bytes());
        home.govern(|tx| {
            tx.grant(&Grant::allow(
                sid,
                who,
                Rights::of(abilities),
                GrantTarget::Scope(scope),
            ))
        })
        .unwrap();
    }
    (who, home.session(who).unwrap())
}

fn present<T: std::fmt::Debug>(val: Disclosed<T>) -> T {
    match val {
        Disclosed::Present(v) => v,
        other => panic!("expected Disclosed::Present, got {other:?}"),
    }
}

/// The load and price each clashing pair shows.
type PairCosts = BTreeMap<(EntityId, EntityId), (i64, Disclosed<Detailed<i64, NoRefusal>>)>;

fn snapshot_state(
    session: &Session<EquivProgram>,
    ids: &[EntityRef<EquivPart>],
) -> (Vec<(i64, i64)>, PairCosts) {
    let pin = session.pin().unwrap();
    let mut scalars = Vec::with_capacity(ids.len());
    let mut pairs = BTreeMap::new();
    for &id in ids {
        let row = pin.view(id).unwrap();
        let quad = pin.output::<QuadLoad>(id).unwrap().unwrap();
        scalars.push((row.doubled, quad));
        for (_, clash) in pin
            .pairs::<CheckClash>(PairQuery::Left(id))
            .unwrap()
            .complete()
            .unwrap()
        {
            let left = present(clash.value(EquivClash::LEFT).unwrap()).id();
            let right = present(clash.value(EquivClash::RIGHT).unwrap()).id();
            let load = present(clash.value(EquivClash::COMBINED_LOAD).unwrap());
            let price = clash.value(EquivClash::JOINT_COST).unwrap();
            pairs.insert((left, right), (load, price));
        }
    }
    (scalars, pairs)
}

#[test]
fn warm_and_post_checkpoint_commits_match_across_five_hundred_derived_nodes_regions_and_pairs() {
    let warm_disk = RamDisk::new();
    let cold_disk = RamDisk::new();
    let warm_quad = Arc::new(Mutex::new(Vec::new()));
    let warm_pair = Arc::new(Mutex::new(Vec::new()));
    let cold_quad = Arc::new(Mutex::new(Vec::new()));
    let cold_pair = Arc::new(Mutex::new(Vec::new()));

    let warm_home = open_equiv(&warm_disk, warm_quad.clone(), warm_pair.clone());
    let cold_home = open_equiv(&cold_disk, cold_quad.clone(), cold_pair.clone());

    let (_, warm_sess) = grant_user(&warm_home, "admin", OWNER, &[SCOPE_A, SCOPE_B]);
    let (cold_admin_id, cold_sess) = grant_user(&cold_home, "admin", OWNER, &[SCOPE_A, SCOPE_B]);

    // 250 entities * 2 derived producers (`doubled` + `QuadLoad`) = 500 derived nodes,
    // plus overlapping spatial boxes creating region reads and settled pairs.
    let seed = |sess: &Session<EquivProgram>| -> Vec<EntityRef<EquivPart>> {
        sess.act(SeedFiveHundred {}).unwrap().into_iter().collect()
    };

    let warm_ids = seed(&warm_sess);
    let cold_ids = seed(&cold_sess);
    assert_eq!(warm_ids, cold_ids);

    // Checkpoint, close, and reopen the second home while keeping `warm_home` in RAM.
    drop(cold_sess);
    worth_query_ops::OpsHome::new(&cold_home)
        .checkpoint()
        .unwrap();
    cold_home.close().unwrap();
    drop(cold_home);

    let cold_home = open_equiv(&cold_disk, cold_quad.clone(), cold_pair.clone());
    let cold_sess = cold_home.session(cold_admin_id).unwrap();

    let warm_before = worth_query_ops::OpsHome::new(&warm_home)
        .diagnostics()
        .settlement_stats::<QuadLoad>(None)
        .unwrap();
    let cold_before = worth_query_ops::OpsHome::new(&cold_home)
        .diagnostics()
        .settlement_stats::<QuadLoad>(None)
        .unwrap();
    warm_quad.lock().unwrap().clear();
    warm_pair.lock().unwrap().clear();
    cold_quad.lock().unwrap().clear();
    cold_pair.lock().unwrap().clear();

    let mutate = |sess: &Session<EquivProgram>, ids: &[EntityRef<EquivPart>]| {
        sess.observe_publication(|session| {
            session.act(MutateFiveHundred {
                a: ids[0],
                b: ids[30],
                c: ids[199],
            })
        })
        .map(|(made, receipt)| (made, receipt.unwrap()))
        .unwrap()
        .1
    };

    let warm_receipt = mutate(&warm_sess, &warm_ids);
    let cold_receipt = mutate(&cold_sess, &cold_ids);

    assert_eq!(
        warm_receipt.derived().evaluated,
        cold_receipt.derived().evaluated
    );

    let mut wq = std::mem::take(&mut *warm_quad.lock().unwrap());
    let mut cq = std::mem::take(&mut *cold_quad.lock().unwrap());
    wq.sort_unstable();
    cq.sort_unstable();
    assert_eq!(
        wq, cq,
        "invalidated derived node set must match warm vs post-checkpoint"
    );
    assert_eq!(
        wq.len(),
        2,
        "only the 2 LOAD-edited parts' QuadLoad nodes may re-evaluate; AREA-only edit stays clean"
    );

    let mut wp = std::mem::take(&mut *warm_pair.lock().unwrap());
    let mut cp = std::mem::take(&mut *cold_pair.lock().unwrap());
    wp.sort_unstable();
    cp.sort_unstable();
    assert_eq!(
        wp, cp,
        "invalidated pair child set must match warm vs post-checkpoint"
    );

    let warm_out = snapshot_state(&warm_sess, &warm_ids);
    let cold_out = snapshot_state(&cold_sess, &cold_ids);
    assert_eq!(warm_out, cold_out);

    let warm_after = worth_query_ops::OpsHome::new(&warm_home)
        .diagnostics()
        .settlement_stats::<QuadLoad>(None)
        .unwrap();
    let cold_after = worth_query_ops::OpsHome::new(&cold_home)
        .diagnostics()
        .settlement_stats::<QuadLoad>(None)
        .unwrap();
    assert_eq!(
        warm_after.settlement.footprint_directory_scans
            - warm_before.settlement.footprint_directory_scans,
        0
    );
    assert_eq!(
        cold_after.settlement.footprint_directory_scans
            - cold_before.settlement.footprint_directory_scans,
        0
    );
}
