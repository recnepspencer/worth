//! A field, a negative point lookup and an empty region, recorded by a
//! installed recipe. No reconstructed write lists or mock comparisons.
use super::fixture::{budget, clock, config_at, grant, principal, EDITED_ELSEWHERE, OWNER, SCOPE};
use std::sync::Arc;
use std::time::Duration;
use worth_query_decl::{
    worth_program, BranchAuthorization, Declares, Entity, EntityRef, EvidenceRef, ExactSum,
    FoldLaw, IndexProbe, Producer, RebacPolicy, Reduced, SpatialBox, Timestamp, WorthAction,
    WorthAnswer, WorthEntity, WorthFold, WorthMultikeyIndex,
};
use worth_query_host::{
    Acted, Draft, Error, GrantTarget, Home, Run, Session, SnapshotRead, Standing, MAIN,
};
use worth_query_open::{ManualClock, RamDisk, RamMedia};
use worth_query_ops::CancellationSource;
use worth_query_ops::PinnedSnapshotOpsExt;
use worth_query_ops::StandingVerdict;
use StandingVerdict::{Current, Expired, ForeignLine, Retired};

#[derive(WorthEntity)]
#[worth(name = "inspection.part")]
pub struct Part {
    length: u64,
    color: u64,
    area: SpatialBox<2>,
    #[worth(valid_until)]
    until: Timestamp,
}

#[derive(WorthMultikeyIndex)]
#[worth(name = "inspection.nearby", on = Part, spatial(area))]
pub struct Nearby;

#[derive(WorthEntity)]
#[worth(name = "inspection.measurement", answers = Measure)]
pub struct Measurement {
    pub part: EntityRef<Part>,
    #[worth(evidence)]
    pub asked: EvidenceRef<Measure>,
    #[worth(answer)]
    pub result: Option<u64>,
}

#[derive(WorthEntity)]
#[worth(name = "inspection.connections", answers = Links)]
pub struct Connections {
    pub part: EntityRef<Part>,
    #[worth(evidence)]
    pub asked: EvidenceRef<Links>,
    #[worth(answer)]
    pub result: Option<u64>,
}

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "inspection.measure", question = EntityRef<Part>, output = u64, reads(Part::{LENGTH, AREA}), memo(Part::LENGTH, Part::AREA), probes(Nearby))]
pub struct Measure;

#[derive(WorthEntity)]
#[worth(name = "inspection.batch")]
pub struct Batch {
    count: u64,
}

#[derive(WorthEntity)]
#[worth(name = "inspection.batch_measurement", answers = BatchLength)]
pub struct BatchMeasurement {
    pub batch: EntityRef<Batch>,
    #[worth(evidence)]
    pub asked: EvidenceRef<BatchLength>,
    #[worth(answer)]
    pub result: Option<u64>,
}

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "inspection.batch_length", question = EntityRef<Batch>, output = u64, reads(Batch::COUNT), memo(Batch::COUNT), uses(Measure))]
pub struct BatchLength;

/// Reading a relation also observes its ends, so they live apart from the
/// part that stores the evidence.
#[derive(WorthEntity)]
#[worth(name = "inspection.station")]
pub struct Station {
    number: u64,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "inspection.link", from = Station, to = Station, acyclic)]
pub struct Link;

#[derive(WorthFold)]
#[worth(name = "inspection.joined", along = Link, node(Station::NUMBER), summary = ExactSum<u8>)]
pub struct Joined;
impl FoldLaw for Joined {
    fn node(_: JoinedNode) -> ExactSum<u8> {
        ExactSum::of(1)
    }
}

/// Reads every link, none of which joins a part.
#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "inspection.links", question = EntityRef<Part>, output = u64, reads(Part::LENGTH), folds(Joined))]
pub struct Links;

#[derive(WorthAction)]
#[worth(
    name = "inspection.edit",
    writes(Part, Measurement, Connections, Batch, BatchMeasurement)
)]
pub struct Edit {}

worth_program! {
    pub struct Inspection;
    name: "inspection", entities: [Part, Station, Measurement, Connections, Batch, BatchMeasurement], relations: [Link], indexes: [Nearby], folds: [Joined], actions: [Edit], recipes: [Measure, Links, BatchLength],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

type Row = EntityRef<Part>;
type Editor = Session<Inspection>;

fn area(x: f64) -> SpatialBox<2> {
    SpatialBox::new([x; 2], [x; 2]).unwrap()
}

fn part() -> Part {
    Part {
        length: 7,
        color: 0,
        area: area(8.),
        until: Timestamp::from_unix_micros(1_000_002),
    }
}

fn edit<T>(
    s: &Editor,
    mut f: impl FnMut(&mut Draft<'_, Inspection, Edit>) -> Result<T, Error>,
) -> T {
    s.act(Run::fresh(s.principal(), Edit {}), |draft, _| f(draft))
        .and_then(Acted::executed)
        .unwrap()
        .0
}

fn open(disk: &RamDisk, time: Arc<ManualClock>) -> Home<Inspection> {
    worth_query_open::HomeBuilder::new(RamMedia::new(disk), config_at(time))
        .bind_recipe::<Measure>(|c, asked| {
            {
                assert!(!c.exists(Row::keyed(SCOPE, b"missing"))?);
                let beside = IndexProbe::overlapping(area(0.)).map_err(Error::from)?;
                assert!(c.probe_ids::<Nearby>(&beside)?.is_empty());
            }
            Ok(c.field(*asked, Part::LENGTH)?.present().unwrap())
        })
        .bind_recipe::<BatchLength>(|c, batch| {
            let mut total = 0;
            let count = c.field(*batch, Batch::COUNT)?.present().unwrap();
            for index in 0..count {
                let part = Row::keyed(SCOPE, &index.to_le_bytes());
                total += crate::suite::one_job::answered(c.ask::<Measure>(&part)?);
            }
            Ok(total)
        })
        .bind_recipe::<Links>(|c, _| {
            let nowhere = EntityRef::<Station>::keyed(SCOPE, b"nowhere");
            Ok(u64::from(
                c.fold::<Joined>(nowhere)? == Reduced::Undisclosed,
            ))
        })
        .open()
        .unwrap()
        .0
}

fn world(disk: &RamDisk, time: Arc<ManualClock>) -> (Home<Inspection>, Editor, Row) {
    let home = open(disk, time);
    let s = home.session(principal(&home, "owner", OWNER)).unwrap();
    let row = edit(&s, |d| d.insert(part()));
    (home, s, row)
}

fn ask(s: &Editor, row: Row) -> EntityRef<Measurement> {
    s.act(Run::fresh(row, Edit {}), |d, _| {
        Ok(d.request_answer::<Measurement>(row)?.row())
    })
    .and_then(Acted::executed)
    .unwrap()
    .0
}

fn check(
    s: &Editor,
    line: EntityRef<Measurement>,
    units: u64,
) -> Result<(StandingVerdict, u64), Error> {
    s.pin()?
        .compute_job(budget(units, 1 << 24), CancellationSource::new().token())?
        .run(|ctx| {
            let result = classify(ctx.standing(line)?);
            Ok((result, ctx.work().ledger().work_units()))
        })
        .map(|(answer, _)| answer)
}

fn classify<A: WorthAnswer>(answer: Option<Standing<A>>) -> StandingVerdict {
    match answer {
        Some(Standing::Current { .. }) => Current,
        Some(Standing::Expired { .. }) => Expired,
        Some(Standing::Retired { .. }) => Retired,
        Some(Standing::Open) => panic!("computed value missing"),
        None => ForeignLine,
    }
}

fn verdict<A: WorthAnswer>(s: &Editor, line: EntityRef<A>) -> StandingVerdict
where
    Inspection: Declares<Entity, A> + Declares<Producer, A::Question>,
{
    classify(s.pin().unwrap().standing(line).unwrap())
}

#[test]
fn revert_preserves_retirement_across_checkpoint_crash_and_cold_pages() {
    let disk = RamDisk::new();
    let (home, s, row) = world(&disk, clock());
    let who = s.principal();

    let line = ask(&s, row);
    assert_eq!(verdict(&s, line), Current);
    edit(&s, |d| d.set(row, Part::LENGTH, 9));
    let changed = s.pin().unwrap().commit();
    assert_eq!(verdict(&s, line), Retired);
    s.history().undo(&s.branch_head().unwrap()).unwrap();
    assert_eq!(verdict(&s, line), Current);
    s.history().redo(&s.branch_head().unwrap()).unwrap();
    assert_eq!(verdict(&s, line), Retired);
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    s.branches().revert_commit(changed).unwrap();
    assert_eq!(s.pin().unwrap().row(row).unwrap().length, 7);
    assert_eq!(verdict(&s, line), Retired);
    drop((s, home));
    disk.crash();
    let home = open(&disk, clock());
    let s = home.session(who).unwrap();
    assert_eq!(s.pin().unwrap().row(row).unwrap().length, 7);
    assert_eq!(verdict(&s, line), Retired);
}

#[test]
fn a_checked_prefix_saves_work_and_a_refusal_never_advances_it() {
    let (home, s, row) = world(&RamDisk::new(), clock());
    let line = ask(&s, row);
    let count = if std::env::var_os("WORTH_LONG_HISTORY").is_some() {
        50_000
    } else {
        32
    };
    for color in 1..=count {
        edit(&s, |d| d.set(row, Part::COLOR, color));
    }
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    assert_eq!(
        check(&s, line, 12).unwrap_err().interruption(),
        Some(worth_query_host::Interruption::BudgetExceeded)
    );
    let cancel = CancellationSource::new();
    let job = s
        .pin()
        .unwrap()
        .compute_job(budget(1000, 1 << 24), cancel.token())
        .unwrap();
    let error = job
        .run(|ctx| {
            cancel.cancel();
            ctx.standing(line).map(classify)
        })
        .unwrap_err();
    assert_eq!(
        error.interruption(),
        Some(worth_query_host::Interruption::Cancelled)
    );
    let (state, cold) = check(&s, line, 1_000_000).unwrap();
    assert_eq!(state, Current);
    assert!(cold > count);
    assert_eq!(check(&s, line, 1).unwrap(), (Current, 1));
}

#[test]
fn the_source_history_matters_even_when_the_merge_agrees_with_both_heads() {
    let (_home, s, row) = world(&RamDisk::new(), clock());
    let source = s.branches().create("source").unwrap();
    s.branches().switch(source).unwrap();
    let line = ask(&s, row);
    edit(&s, |d| d.set(row, Part::LENGTH, 9));
    edit(&s, |d| d.set(row, Part::LENGTH, 7));
    s.branches().switch(MAIN).unwrap();
    edit(&s, |d| d.set(row, Part::COLOR, 4));
    let review = s
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(source))
        .unwrap();
    s.branches()
        .merge_branch(source, Some(review.digest().unwrap()), None)
        .unwrap();
    assert_eq!(verdict(&s, line), Retired);
}

#[test]
fn the_clock_floor_expires_an_unprojected_deadline_on_reopen() {
    let disk = RamDisk::new();
    let time = clock();
    let (home, s, row) = world(&disk, time.clone());
    let who = s.principal();
    let line = ask(&s, row);
    time.advance(Duration::from_micros(2)).unwrap();
    assert_eq!(verdict(&s, line), Expired);
    edit(&s, |d| d.set(row, Part::COLOR, 4));
    drop((s, home));
    disk.crash();
    let home = open(&disk, clock());
    assert_eq!(verdict(&home.session(who).unwrap(), line), Expired);
}

fn merged(source_asks: bool, change: bool) -> StandingVerdict {
    let (_home, s, row) = world(&RamDisk::new(), clock());
    let other = s.branches().create("other").unwrap();
    if source_asks {
        s.branches().switch(other).unwrap();
    }
    let line = ask(&s, row);
    s.branches()
        .switch(if source_asks { MAIN } else { other })
        .unwrap();
    if change {
        edit(&s, |d| d.set(row, Part::LENGTH, 8));
    } else {
        edit(&s, |d| d.set(row, Part::COLOR, 2));
    }
    if !source_asks {
        s.branches().switch(MAIN).unwrap();
    }
    let review = s
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(other))
        .unwrap();
    s.branches()
        .merge_branch(other, Some(review.digest().unwrap()), None)
        .unwrap();
    let pin = s.pin().unwrap();
    assert_eq!(pin.view(line).unwrap(), row);
    verdict(&s, line)
}

fn movable(home: &Home<Inspection>, s: &Editor) -> Row {
    grant(
        home,
        ("elsewhere", s.principal()),
        OWNER,
        GrantTarget::Scope(EDITED_ELSEWHERE[0]),
    );
    edit(s, |d| d.insert(part()))
}

fn ask_links(s: &Editor, row: Row) -> EntityRef<Connections> {
    s.act(Run::fresh(row, Edit {}), |d, _| {
        Ok(d.request_answer::<Connections>(row)?.row())
    })
    .and_then(Acted::executed)
    .unwrap()
    .0
}

mod history_evidence;
