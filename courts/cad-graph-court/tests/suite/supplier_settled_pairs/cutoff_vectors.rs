//! Replays `keyedChildCutoffVector` of
//! `proofs/lean/WorthSignal/WorthSignal.lean` through settled pairs: which
//! callbacks one edit runs, what they read, and what the pair then holds.
use super::*;
use worth_query_ops::{OpsReadExt, PairQuery};

const MODEL: &str = include_str!("../../../../../proofs/lean/WorthSignal/WorthSignal.lean");

/// Rows of `(decideRuns, detailRuns, replayedSiblingReads, output, subOutput)`.
fn vector() -> Vec<[i64; 5]> {
    let start = MODEL.find("def keyedChildCutoffVector").unwrap();
    let body = MODEL[start..].split("\n\n").next().unwrap();
    let rows = body.split(":=").nth(1).unwrap().split('[').skip(1);
    let numbers = |row: &str| {
        let digits = row.split(|c: char| !c.is_ascii_digit());
        digits.filter_map(|n| n.parse().ok()).collect::<Vec<i64>>()
    };
    let rows = rows.map(numbers).filter(|row| !row.is_empty());
    rows.map(|row| row.try_into().unwrap()).collect()
}

/// What the callbacks did since last asked: each pair's right end and the
/// fields read for it.
#[derive(Clone, Default)]
struct Reads {
    decided: Arc<Mutex<Vec<(EntityId, u64)>>>,
    priced: Arc<Mutex<Vec<(EntityId, u64)>>>,
}

/// The model's `clampProg`: the open value is capped at 100, and the detail
/// adds the partner's cost.
fn open(disk: &RamDisk, reads: &Reads) -> Home<CadPairProgram> {
    let config = HomeConfig::new(
        HomeId::from_bytes([0xC5; 16]),
        Arc::new(ManualClock::new(Timestamp::from_unix_micros(10_000))),
        CursorKey::new([0xD1; 32]),
    );
    let Reads { decided, priced } = reads.clone();
    worth_query_open::HomeBuilder::<CadPairProgram>::new(RamMedia::new(disk), config)
        .bind_pair_producer::<CheckFit>(
            move |reads, _, right| {
                let open = reads.read_field(right, PartnerPart::CLEARANCE_UM)?;
                decided.lock().unwrap().push((right.id(), 1));
                Ok(Some(FitCheckOpen {
                    margin_um: open.min(100),
                }))
            },
            Box::new(move |reads, _, right, open| {
                let cost = reads.read_field(right, PartnerPart::UNIT_COST)?;
                priced.lock().unwrap().push((right.id(), 1));
                Ok(open.margin_um + cost)
            }),
        )
        .open()
        .unwrap()
        .0
}

/// Settles two partners of one anchor at `(101, 5)`, edits the first, and
/// observes the edited pair and its sibling as the model does.
fn observe(
    clearance_um: Option<i64>,
    unit_cost: Option<i64>,
    bounds: Option<SpatialBox<3>>,
) -> [[i64; 5]; 2] {
    let reads = Reads::default();
    let home = open(&RamDisk::new(), &reads);
    let (_, admin) = grant_user(&home, "integrator", ADMIN_RIGHTS, &ALL_SUPPLIERS);
    let (anchor, partners_vec) = admin
        .act(Run::fresh(SeedScene {
            anchor_bounds: cube(0.0, 0.0, 0.0, 5.0),
            tolerance_um: 0,
            rework_cost: 0,
            partners: BoundedVec::new(vec![
                PartnerSpec {
                    supplier: 1,
                    bounds: cube(1.0, 1.0, 1.0, 2.0),
                    clearance_um: 101,
                    unit_cost: 5,
                },
                PartnerSpec {
                    supplier: 2,
                    bounds: cube(1.0, 1.0, 1.0, 2.0),
                    clearance_um: 101,
                    unit_cost: 5,
                },
            ])
            .unwrap(),
        }))
        .and_then(Acted::executed)
        .unwrap()
        .0;
    let partners = [partners_vec[0], partners_vec[1]];
    let take = || {
        let decided = std::mem::take(&mut *reads.decided.lock().unwrap());
        (decided, std::mem::take(&mut *reads.priced.lock().unwrap()))
    };
    let (decided, priced) = take();
    assert_eq!((decided.len(), priced.len()), (2, 2));
    let replayed = || {
        let stats = worth_query_ops::OpsHome::new(&home)
            .diagnostics()
            .pair_stats::<CheckFit>();
        stats.replayed_sibling_reads
    };
    let before = replayed();
    admin
        .act(Run::fresh(EditPartner {
            partner: partners[0],
            clearance_um,
            unit_cost,
            bounds,
        }))
        .and_then(Acted::executed)
        .unwrap();
    let (decided, priced) = take();
    // The sibling's inputs stand, so whatever its callbacks read again was
    // replayed. The host's own count of it has to agree.
    let sibling = decided.iter().chain(&priced);
    let sibling = sibling.filter(|(right, _)| *right == partners[1].id());
    let traced: u64 = sibling.map(|(_, fields)| fields).sum();
    assert_eq!(replayed() - before, traced);
    let pin = admin.pin().unwrap();
    let rows = pin.pairs::<CheckFit>(PairQuery::Left(anchor)).unwrap();
    let rows = rows.complete().unwrap();
    partners.map(|partner| {
        let (_, row) = rows
            .iter()
            .find(|(_, row)| present(row.value(FitCheck::RIGHT).unwrap()) == partner)
            .unwrap();
        let Detailed::Computed(detail) = present(row.value(FitCheck::MITIGATION_COST).unwrap());
        let runs = |calls: &[(EntityId, u64)]| {
            let of = calls.iter().filter(|(right, _)| *right == partner.id());
            i64::try_from(of.count()).unwrap()
        };
        [
            runs(&decided),
            runs(&priced),
            i64::try_from(traced).unwrap(),
            present(row.value(FitCheck::MARGIN_UM).unwrap()),
            detail,
        ]
    })
}

#[test]
fn each_edit_runs_the_callbacks_the_lean_vector_allows_and_replays_no_sibling() {
    let [capped, sibling] = observe(Some(102), None, None);
    let [changed, beside_changed] = observe(Some(50), None, None);
    let [detailed, beside_detailed] = observe(None, Some(9), None);
    assert_eq!(vec![sibling, capped, changed, detailed], vector());
    assert_eq!([beside_changed, beside_detailed], [sibling; 2]);
    // Moving a partner within reach joins the anchor again, and still
    // neither pair's own inputs moved.
    let moved = observe(None, None, Some(cube(1.0, 1.0, 1.0, 3.0)));
    assert_eq!(moved, [sibling; 2]);
}
