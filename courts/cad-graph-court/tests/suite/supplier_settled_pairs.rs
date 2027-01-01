//! Dynamic keyed child-node pair isolation:
//! 1. 1 left anchor + 200 overlapping partners; editing 1 partner runs
//!    `pair_evaluations == 1` and `replayed_sibling_reads == 0` (warm and
//!    post-checkpoint).
//! 2. 4-supplier CAD assembly settled-pair clearance with per-supplier
//!    disclosure, restricted cost pricing, and warm vs post-checkpoint parity.

mod add_hole;
mod cutoff_vectors;
mod faces;
mod four_suppliers;
mod lifecycle;
mod split_lineage;

use std::sync::{Arc, Mutex};

use worth_query_decl::lowering::*;
use worth_query_decl::*;
use worth_query_host::{Draft, Error, Grant, GrantTarget, Home, HomeId, Session, MAIN};
use worth_query_open::{CursorKey, HomeConfig, ManualClock, RamDisk, RamMedia};

const SUPPLIER_A: ScopeKey = ScopeKey::__from_raw_storage(0x5001);
const SUPPLIER_B: ScopeKey = ScopeKey::__from_raw_storage(0x5002);
const SUPPLIER_C: ScopeKey = ScopeKey::__from_raw_storage(0x5003);
const SUPPLIER_D: ScopeKey = ScopeKey::__from_raw_storage(0x5004);
const ALL_SUPPLIERS: [ScopeKey; 4] = [SUPPLIER_A, SUPPLIER_B, SUPPLIER_C, SUPPLIER_D];

const ADMIN_RIGHTS: &[Ability] = &[
    Ability::Read,
    Ability::ReadSensitive,
    Ability::Write,
    Ability::Merge,
    Ability::Delete,
];

#[derive(WorthEntity)]
#[worth(name = "cad_pairs.anchor")]
pub struct AnchorPart {
    pub bounds: SpatialBox<3>,
    pub tolerance_um: i64,
    #[worth(sensitive)]
    pub rework_cost: i64,
}

#[derive(WorthEntity)]
#[worth(name = "cad_pairs.partner")]
pub struct PartnerPart {
    pub bounds: SpatialBox<3>,
    pub clearance_um: i64,
    #[worth(sensitive)]
    pub unit_cost: i64,
}

#[derive(WorthIndex)]
#[worth(name = "cad_pairs.anchor_boxes", on = AnchorPart, spatial(bounds))]
pub struct AnchorBoxes;

#[derive(WorthIndex)]
#[worth(name = "cad_pairs.partner_boxes", on = PartnerPart, spatial(bounds))]
pub struct PartnerBoxes;

#[derive(WorthSettledRow)]
#[worth(name = "cad_pairs.fit", key(left, right), witnessed_by(left, right))]
pub struct FitCheck {
    pub left: EntityRef<AnchorPart>,
    pub right: EntityRef<PartnerPart>,
    pub margin_um: i64,
    #[worth(sensitive)]
    pub mitigation_cost: Detailed<i64, NoRefusal>,
}

#[worth_query_decl::settle_inputs(reads(AnchorPart::REWORK_COST, PartnerPart::UNIT_COST))]
pub struct CheckFitDetail;

#[derive(WorthPairProducer)]
#[worth(
    name = "cad_pairs.check_fit",
    left = AnchorBoxes,
    right = PartnerBoxes,
    row = FitCheck,
    pad = 0.25,
    reads(AnchorPart::TOLERANCE_UM, PartnerPart::CLEARANCE_UM),
    detail = CheckFitDetail
)]
pub struct CheckFit;

#[derive(Clone, Copy, WorthBinaryValue)]
#[worth(name = "cad_pairs.partner_spec")]
pub struct PartnerSpec {
    pub supplier: u8,
    pub bounds: SpatialBox<3>,
    pub clearance_um: i64,
    pub unit_cost: i64,
}

#[worth_query_host::action(name = "cad_pairs.seed_200", writes(AnchorPart, PartnerPart))]
pub fn seed_two_hundred(
    d: &mut Draft<'_, CadPairProgram, SeedTwoHundred>,
) -> Result<
    (
        EntityRef<AnchorPart>,
        worth_query_decl::BoundedVec<EntityRef<PartnerPart>, 65536>,
    ),
    Error,
> {
    let anchor = d.in_scope(SUPPLIER_A).insert(AnchorPart {
        bounds: cube(0.0, 0.0, 0.0, 10.0),
        tolerance_um: 50,
        rework_cost: 100,
    })?;
    let mut partners = Vec::with_capacity(200);
    for i in 0..200usize {
        let scope = ALL_SUPPLIERS[i % 4];
        let p = d.in_scope(scope).insert(PartnerPart {
            bounds: cube(1.0, 1.0, 1.0, 2.0),
            clearance_um: 100 + i as i64,
            unit_cost: 20 + i as i64,
        })?;
        partners.push(p);
    }
    let (v0, v1) = (anchor, partners);
    Ok((v0, worth_query_decl::BoundedVec::new(v1)?))
}

#[worth_query_host::action(name = "cad_pairs.seed_scene", writes(AnchorPart, PartnerPart))]
pub fn seed_scene(
    d: &mut Draft<'_, CadPairProgram, SeedScene>,
    anchor_bounds: SpatialBox<3>,
    tolerance_um: i64,
    rework_cost: i64,
    partners: BoundedVec<PartnerSpec, 8>,
) -> Result<
    (
        EntityRef<AnchorPart>,
        worth_query_decl::BoundedVec<EntityRef<PartnerPart>, 65536>,
    ),
    Error,
> {
    let anchor = d.in_scope(SUPPLIER_A).insert(AnchorPart {
        bounds: anchor_bounds,
        tolerance_um,
        rework_cost,
    })?;
    let mut out = Vec::with_capacity(partners.as_slice().len());
    for p in partners.as_slice() {
        let scope = ALL_SUPPLIERS[usize::from(p.supplier) % 4];
        out.push(d.in_scope(scope).insert(PartnerPart {
            bounds: p.bounds,
            clearance_um: p.clearance_um,
            unit_cost: p.unit_cost,
        })?);
    }
    let (v0, v1) = (anchor, out);
    Ok((v0, worth_query_decl::BoundedVec::new(v1)?))
}

#[worth_query_host::action(name = "cad_pairs.add_partner", writes(PartnerPart))]
pub fn add_partner(
    d: &mut Draft<'_, CadPairProgram, AddPartner>,
    spec: PartnerSpec,
) -> Result<EntityRef<PartnerPart>, Error> {
    let scope = ALL_SUPPLIERS[usize::from(spec.supplier) % 4];
    d.in_scope(scope).insert(PartnerPart {
        bounds: spec.bounds,
        clearance_um: spec.clearance_um,
        unit_cost: spec.unit_cost,
    })
}

#[worth_query_host::action(name = "cad_pairs.edit_partner", writes(PartnerPart))]
pub fn edit_partner(
    d: &mut Draft<'_, CadPairProgram, EditPartner>,
    partner: EntityRef<PartnerPart>,
    clearance_um: Option<i64>,
    unit_cost: Option<i64>,
    bounds: Option<SpatialBox<3>>,
) -> Result<(), Error> {
    if let Some(c) = clearance_um {
        d.set(partner, PartnerPart::CLEARANCE_UM, c)?;
    }
    if let Some(u) = unit_cost {
        d.set(partner, PartnerPart::UNIT_COST, u)?;
    }
    if let Some(b) = bounds {
        d.set(partner, PartnerPart::BOUNDS, b)?;
    }
    Ok(())
}

#[worth_query_host::action(name = "cad_pairs.move_anchor", writes(AnchorPart))]
pub fn move_anchor(
    d: &mut Draft<'_, CadPairProgram, MoveAnchor>,
    anchor: EntityRef<AnchorPart>,
    supplier: Option<u8>,
    bounds: Option<SpatialBox<3>>,
) -> Result<(), Error> {
    if let Some(s) = supplier {
        d.move_scope(anchor, ALL_SUPPLIERS[usize::from(s) % 4])?;
    }
    if let Some(b) = bounds {
        d.set(anchor, AnchorPart::BOUNDS, b)?;
    }
    Ok(())
}

worth_program! {
    pub struct CadPairProgram;
    name: "cad_pairs.program",

    declare: [
        CheckFit, AnchorBoxes, PartnerBoxes, AnchorPart, PartnerPart, FitCheck,
        SeedTwoHundred, SeedScene, AddPartner, EditPartner, MoveAnchor,
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn cube(x: f64, y: f64, z: f64, side: f64) -> SpatialBox<3> {
    SpatialBox::new([x, y, z], [x + side, y + side, z + side]).unwrap()
}

fn present<T: std::fmt::Debug>(val: Disclosed<T>) -> T {
    match val {
        Disclosed::Present(v) => v,
        other => panic!("expected Disclosed::Present, got {other:?}"),
    }
}

#[derive(Clone, Default)]
struct PairTrace {
    decided: Arc<Mutex<Vec<(EntityId, EntityId)>>>,
    priced: Arc<Mutex<Vec<(EntityId, EntityId)>>>,
}

impl PairTrace {
    fn take(&self) -> (Vec<(EntityId, EntityId)>, Vec<(EntityId, EntityId)>) {
        let mut d = std::mem::take(&mut *self.decided.lock().unwrap());
        let mut p = std::mem::take(&mut *self.priced.lock().unwrap());
        d.sort_unstable();
        p.sort_unstable();
        (d, p)
    }
}

fn open_cad_pairs(disk: &RamDisk, trace: &PairTrace) -> Home<CadPairProgram> {
    let config = HomeConfig::new(
        HomeId::from_bytes([0xC4; 16]),
        Arc::new(ManualClock::new(Timestamp::from_unix_micros(10_000))),
        CursorKey::new([0xD0; 32]),
    )
    .birth_key(super::paired_key());
    let decided = trace.decided.clone();
    let priced = trace.priced.clone();
    worth_query_open::HomeBuilder::<CadPairProgram>::new(RamMedia::new(disk), config)
        .bind_pair_producer::<CheckFit>(
            move |reads, left, right| {
                decided.lock().unwrap().push((left.id(), right.id()));
                let tol = reads.read_field(left, AnchorPart::TOLERANCE_UM)?;
                let clr = reads.read_field(right, PartnerPart::CLEARANCE_UM)?;
                Ok(Some(FitCheckOpen {
                    margin_um: clr - tol,
                }))
            },
            Box::new(move |reads, left, right, open| {
                priced.lock().unwrap().push((left.id(), right.id()));
                let rework = reads.read_field(left, AnchorPart::REWORK_COST)?;
                let unit = reads.read_field(right, PartnerPart::UNIT_COST)?;
                Ok(rework + unit + open.margin_um.abs())
            }),
        )
        .open()
        .unwrap()
        .0
}

fn grant_user<P: WorthProgram>(
    home: &Home<P>,
    name: &str,
    abilities: &[Ability],
    scopes: &[ScopeKey],
) -> (EntityId, Session<P>) {
    let who = home
        .govern(|tx| tx.set_principal(name.as_bytes(), true))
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
    let bid = worth_query_host::grant_named(format!("{name}@main").as_bytes());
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
        let sid = worth_query_host::grant_named(format!("{name}@scope{idx}").as_bytes());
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

#[test]
fn editing_one_of_two_hundred_partners_evaluates_one_pair_with_zero_sibling_replay() {
    let disk = RamDisk::new();
    let trace = PairTrace::default();
    let home = open_cad_pairs(&disk, &trace);
    let (admin_id, admin) = grant_user(&home, "integrator", ADMIN_RIGHTS, &ALL_SUPPLIERS);

    let (anchor, partners) = admin.act(SeedTwoHundred {}).unwrap();

    let (initial_decided, initial_priced) = trace.take();
    assert_eq!(initial_decided.len(), 200);
    assert_eq!(initial_priced.len(), 200);

    // Warm edit of 1 partner's clearance field -> exactly 1 decide callback, 0 sibling reads.
    let before = worth_query_ops::OpsHome::new(&home)
        .diagnostics()
        .pair_stats::<CheckFit>();
    let target = partners[137];
    admin
        .act(EditPartner {
            partner: target,
            clearance_um: Some(999),
            unit_cost: None,
            bounds: None,
        })
        .unwrap();
    let (decided, priced) = trace.take();
    let after = worth_query_ops::OpsHome::new(&home)
        .diagnostics()
        .pair_stats::<CheckFit>();
    assert_eq!(decided, vec![(anchor.id(), target.id())]);
    assert_eq!(priced, vec![(anchor.id(), target.id())]);
    assert_eq!(after.pair_evaluations - before.pair_evaluations, 1);
    assert_eq!(after.replayed_sibling_reads, 0);

    // Detail-only edit on 1 partner -> 0 decide callbacks, 1 detail callback, 0 sibling reads.
    let before = worth_query_ops::OpsHome::new(&home)
        .diagnostics()
        .pair_stats::<CheckFit>();
    admin
        .act(EditPartner {
            partner: partners[42],
            clearance_um: None,
            unit_cost: Some(777),
            bounds: None,
        })
        .unwrap();
    let (decided, priced) = trace.take();
    let after = worth_query_ops::OpsHome::new(&home)
        .diagnostics()
        .pair_stats::<CheckFit>();
    assert!(decided.is_empty());
    assert_eq!(priced, vec![(anchor.id(), partners[42].id())]);
    assert_eq!(after.pair_evaluations - before.pair_evaluations, 0);
    assert_eq!(after.replayed_sibling_reads, 0);

    // Checkpoint, close, reopen -> edit 1 partner -> STILL 1 pair evaluation & 0 sibling reads.
    drop(admin);
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    home.close().unwrap();
    drop(home);

    let home = open_cad_pairs(&disk, &trace);
    let admin = home.session(admin_id).unwrap();
    let before = worth_query_ops::OpsHome::new(&home)
        .diagnostics()
        .pair_stats::<CheckFit>();
    let target2 = partners[19];
    admin
        .act(EditPartner {
            partner: target2,
            clearance_um: Some(888),
            unit_cost: None,
            bounds: None,
        })
        .unwrap();
    let (decided, priced) = trace.take();
    let after = worth_query_ops::OpsHome::new(&home)
        .diagnostics()
        .pair_stats::<CheckFit>();
    assert_eq!(decided, vec![(anchor.id(), target2.id())]);
    assert_eq!(priced, vec![(anchor.id(), target2.id())]);
    assert_eq!(after.pair_evaluations - before.pair_evaluations, 1);
    assert_eq!(after.replayed_sibling_reads, 0);
}

#[test]
fn supplier_receipt_hides_different_operator_commit_work() {
    let measure = |hidden| {
        let home = open_cad_pairs(&RamDisk::new(), &PairTrace::default());
        let (_, admin) = grant_user(&home, "integrator", ADMIN_RIGHTS, &ALL_SUPPLIERS);
        let (_, supplier) = grant_user(
            &home,
            "vendor",
            &[Ability::Read, Ability::Write],
            &[SUPPLIER_A],
        );
        let partners = if hidden {
            vec![PartnerSpec {
                supplier: 1,
                bounds: cube(0., 0., 0., 2.),
                clearance_um: 100,
                unit_cost: 20,
            }]
        } else {
            Vec::new()
        };
        let (anchor, _) = admin
            .act(SeedScene {
                anchor_bounds: cube(100., 0., 0., 2.),
                tolerance_um: 50,
                rework_cost: 100,
                partners: BoundedVec::new(partners).unwrap(),
            })
            .unwrap();
        let feed = worth_query_ops::OpsHome::new(&home)
            .diagnostics()
            .subscribe_transactions()
            .unwrap();
        let (_, receipt) = supplier
            .observe_publication(|session| {
                session.act(MoveAnchor {
                    anchor,
                    supplier: None,
                    bounds: Some(cube(0., 0., 0., 2.)),
                })
            })
            .unwrap();
        let receipt = receipt.unwrap();
        let event = feed.poll().unwrap().unwrap().pop().unwrap();
        assert_eq!(event.commit, receipt.commit());
        let work = event.work.unwrap();
        assert!(work.spatial_probes > 0, "{work:?}");
        assert_eq!(work.pair_checks, u64::from(hidden), "{work:?}");
        let pin = supplier.pin().unwrap();
        let pairs = pin
            .pairs::<CheckFit>(worth_query_host::PairQuery::Left(anchor))
            .unwrap()
            .complete()
            .unwrap();
        assert!(pairs.is_empty());
        let bounds = present(pin.field(anchor, AnchorPart::BOUNDS).unwrap());
        assert_eq!(bounds, cube(0., 0., 0., 2.));
        let tolerance = pin.field(anchor, AnchorPart::TOLERANCE_UM).unwrap();
        let cost = pin.field(anchor, AnchorPart::REWORK_COST).unwrap();
        format!(
            "{:?} {bounds:?} {tolerance:?} {cost:?} {}",
            receipt.derived(),
            pairs.len()
        )
        .into_bytes()
    };
    assert_eq!(measure(false), measure(true));
}
