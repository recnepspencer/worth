//! A field, a negative point lookup and an empty region, recorded by a
//! installed recipe. No reconstructed write lists or mock comparisons.
use super::fixture::{budget, clock, config_at, grant, principal, EDITED_ELSEWHERE, OWNER, SCOPE};
use std::sync::Arc;
use std::time::Duration;
use worth_query_decl::{
    worth_program, BranchAuthorization, Declares, Entity, EntityRef, EvidenceRef, ExactSum,
    FoldLaw, IndexProbe, Producer, RebacPolicy, Reduced, SpatialBox, Timestamp, WorthAction,
    WorthAnswer, WorthFold, WorthMultikeyIndex, WorthProducer, WorthSchema,
};
use worth_query_host::Stop;
use worth_query_host::{
    Acted, CancellationSource, Draft, Error, ExecutionStop, GrantTarget, Home, ManualClock,
    RamDisk, RamMedia, Run, Session, Standing, StandingVerdict, MAIN,
};
use StandingVerdict::{Current, Expired, ForeignLine, Retired};

#[derive(WorthSchema)]
#[worth(entity = "inspection.part")]
pub struct Part {
    length: u64,
    color: u64,
    area: SpatialBox<2>,
    #[worth(valid_until)]
    until: Timestamp,
}

#[derive(WorthMultikeyIndex)]
#[worth(index = "inspection.nearby", on = Part, spatial(area))]
pub struct Nearby;

#[derive(WorthSchema)]
#[worth(entity = "inspection.measurement", answers = Measure)]
pub struct Measurement {
    pub part: EntityRef<Part>,
    #[worth(evidence)]
    pub asked: EvidenceRef<Measure>,
    #[worth(answer)]
    pub result: Option<u64>,
}

#[derive(WorthSchema)]
#[worth(entity = "inspection.connections", answers = Links)]
pub struct Connections {
    pub part: EntityRef<Part>,
    #[worth(evidence)]
    pub asked: EvidenceRef<Links>,
    #[worth(answer)]
    pub result: Option<u64>,
}

#[derive(WorthProducer)]
#[worth(producer = "inspection.measure", evaluation = fresh, question = EntityRef<Part>, output = u64, reads(Part::{LENGTH, AREA}), memo(Part::LENGTH, Part::AREA), probes(Nearby))]
pub struct Measure;

#[derive(WorthSchema)]
#[worth(entity = "inspection.batch")]
pub struct Batch {
    count: u64,
}

#[derive(WorthSchema)]
#[worth(entity = "inspection.batch_measurement", answers = BatchLength)]
pub struct BatchMeasurement {
    pub batch: EntityRef<Batch>,
    #[worth(evidence)]
    pub asked: EvidenceRef<BatchLength>,
    #[worth(answer)]
    pub result: Option<u64>,
}

#[derive(WorthProducer)]
#[worth(producer = "inspection.batch_length", evaluation = fresh, question = EntityRef<Batch>, output = u64, reads(Batch::COUNT), memo(Batch::COUNT), uses(Measure))]
pub struct BatchLength;

/// Reading a relation also observes its ends, so they live apart from the
/// part that stores the evidence.
#[derive(WorthSchema)]
#[worth(entity = "inspection.station")]
pub struct Station {
    number: u64,
}

#[derive(WorthSchema)]
#[worth(relation = "inspection.link", from = Station, to = Station, acyclic)]
pub struct Link;

#[derive(WorthFold)]
#[worth(fold = "inspection.joined", along = Link, node(Station::NUMBER), summary = ExactSum<u8>)]
pub struct Joined;
impl FoldLaw for Joined {
    fn node(_: JoinedNode) -> ExactSum<u8> {
        ExactSum::of(1)
    }
}

/// Reads every link, none of which joins a part.
#[derive(WorthProducer)]
#[worth(producer = "inspection.links", evaluation = fresh, question = EntityRef<Part>, output = u64, reads(Part::LENGTH), folds(Joined))]
pub struct Links;

#[derive(WorthAction)]
#[worth(
    action = "inspection.edit",
    writes(Part, Measurement, Connections, Batch, BatchMeasurement)
)]
pub struct Edit {}

worth_program! {
    pub struct Inspection;
    name: "inspection", entities: [Part, Station, Measurement, Connections, Batch, BatchMeasurement], relations: [Link], indexes: [Nearby], folds: [Joined], actions: [Edit], producers: [Measure, Links, BatchLength],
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

fn edit<T>(s: &Editor, f: impl FnMut(&mut Draft<'_, Inspection, Edit>) -> Result<T, Error>) -> T {
    s.act::<Edit, _>(Run::Fresh, s.principal(), None, f)
        .and_then(Acted::executed)
        .unwrap()
        .0
}

fn open(disk: &RamDisk, time: Arc<ManualClock>) -> Home<Inspection> {
    Home::builder(RamMedia::new(disk), config_at(time))
        .recipe::<Measure>(|c, asked| {
            {
                assert!(!c.exists(Row::keyed(SCOPE, b"missing"))?);
                let beside = IndexProbe::overlapping(area(0.)).map_err(Error::from)?;
                assert!(c.probe_ids::<Nearby>(&beside)?.is_empty());
            }
            Ok(c.field(*asked, Part::LENGTH)?.present().unwrap())
        })
        .recipe::<BatchLength>(|c, batch| {
            let mut total = 0;
            let count = c.field(*batch, Batch::COUNT)?.present().unwrap();
            for index in 0..count {
                let part = Row::keyed(SCOPE, &index.to_le_bytes());
                total += crate::suite::one_job::answered(c.ask::<Measure>(&part)?);
            }
            Ok(total)
        })
        .recipe::<Links>(|c, _| {
            let nowhere = EntityRef::<Station>::keyed(SCOPE, b"nowhere");
            Ok(u64::from(
                c.folded::<Joined>(nowhere)? == Reduced::Undisclosed,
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
    s.act::<Edit, _>(Run::Fresh, row.id(), None, |d| {
        Ok(d.ask::<Measurement>(row)?.row())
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
    s.compute_job(budget(units, 1 << 24), CancellationSource::new().token())?
        .run(|ctx| {
            let result = classify(ctx.snapshot().standing_with(line, ctx.work())?);
            Ok((result, ctx.work().ledger().work_units()))
        })
        .map(|(answer, _)| answer)
}

fn classify<A: WorthAnswer>(answer: Option<Standing<'_, A>>) -> StandingVerdict {
    match answer {
        Some(Standing::Current(_)) => Current,
        Some(Standing::Expired { .. }) => Expired,
        Some(Standing::Retired(_)) => Retired,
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
    home.checkpoint().unwrap();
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
    home.checkpoint().unwrap();
    assert_eq!(
        check(&s, line, 12).unwrap_err().interruption(),
        Some(Stop::Execution(ExecutionStop::BudgetExceeded))
    );
    let cancel = CancellationSource::new();
    let job = s
        .compute_job(budget(1000, 1 << 24), cancel.token())
        .unwrap();
    let error = job
        .run(|ctx| {
            cancel.cancel();
            ctx.snapshot().standing_with(line, ctx.work()).map(classify)
        })
        .unwrap_err();
    assert_eq!(
        error.interruption(),
        Some(Stop::Execution(ExecutionStop::Cancelled))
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
    let review = s.branches().review(source).unwrap();
    s.branches()
        .merge_branch(source, Some(review.digest()), None)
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
    let review = s.branches().review(other).unwrap();
    s.branches()
        .merge_branch(other, Some(review.digest()), None)
        .unwrap();
    let pin = s.pin().unwrap();
    assert_eq!(pin.view(line).unwrap(), row);
    verdict(&s, line)
}

#[test]
fn persisted_lines_match_the_lean_vector() {
    let mut seen = Vec::new();
    let (_home, s, row) = world(&RamDisk::new(), clock());
    let foreign = s.branches().create("elsewhere").unwrap();
    let line = ask(&s, row);
    let asking = s.pin().unwrap().commit();
    seen.push(verdict(&s, line));
    edit(&s, |d| d.set(row, Part::COLOR, 1));
    edit(&s, |d| d.set(row, Part::AREA, area(4.)));
    seen.push(verdict(&s, line));
    edit(&s, |d| d.set(row, Part::LENGTH, 8));
    edit(&s, |d| d.set(row, Part::LENGTH, 7));
    seen.push(verdict(&s, line));
    // A fresh reader has no checked prefix for this line.
    let reader = _home.session(principal(&_home, "reader", OWNER)).unwrap();
    seen.push(verdict(&reader, line));
    s.branches().switch(foreign).unwrap();
    s.branches().cherry_pick(asking).unwrap();
    assert_eq!(s.pin().unwrap().view(line).unwrap(), row);
    seen.push(verdict(&s, line));

    let (_home, s, row) = world(&RamDisk::new(), clock());
    let line = ask(&s, row);
    let inserted = edit(&s, |d| d.insert_keyed(b"missing", part()));
    assert_eq!(inserted, Row::keyed(SCOPE, b"missing"));
    edit(&s, |d| d.delete(inserted));
    seen.push(verdict(&s, line));

    let (_home, s, row) = world(&RamDisk::new(), clock());
    let line = ask(&s, row);
    edit(&s, |d| d.set(row, Part::AREA, area(0.)));
    edit(&s, |d| d.set(row, Part::AREA, area(8.)));
    seen.push(verdict(&s, line));
    seen.extend([
        merged(false, false),
        merged(true, false),
        merged(true, true),
    ]);

    let time = clock();
    let (_home, s, row) = world(&RamDisk::new(), time.clone());
    let line = ask(&s, row);
    for _ in 0..3 {
        time.advance(Duration::from_micros(1)).unwrap();
        seen.push(verdict(&s, line));
    }
    let lean = include_str!("../../../../proofs/lean/composition/durable_answers/AnswerLine.lean");
    let vector = lean
        .split_once("def lineVector : List Nat := ")
        .unwrap()
        .1
        .lines()
        .next()
        .unwrap();
    let codes: Vec<_> = seen
        .iter()
        .map(|v| match v {
            Current => 0,
            Retired => 1,
            Expired => 2,
            ForeignLine => 3,
        })
        .collect();
    assert_eq!(format!("{codes:?}"), vector, "{seen:?}");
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
    s.act::<Edit, _>(Run::Fresh, row.id(), None, |d| {
        Ok(d.ask::<Connections>(row)?.row())
    })
    .and_then(Acted::executed)
    .unwrap()
    .0
}

#[test]
fn moving_scope_retires_a_whole_relation_observation() {
    let (home, s, row) = world(&RamDisk::new(), clock());
    let other = movable(&home, &s);
    let line = ask_links(&s, row);
    edit(&s, |d| d.move_scope(other, EDITED_ELSEWHERE[0]));
    assert_eq!(verdict(&s, line), Retired);
}

#[test]
fn imported_relation_evidence_crosses_the_epoch_from_the_source() {
    let (home, s, row) = world(&RamDisk::new(), clock());
    let other = movable(&home, &s);
    let source = s.branches().create("source").unwrap();
    s.branches().switch(source).unwrap();
    let line = ask_links(&s, row);
    s.branches().switch(MAIN).unwrap();
    edit(&s, |d| d.move_scope(other, EDITED_ELSEWHERE[0]));
    let review = s.branches().review(source).unwrap();
    s.branches()
        .merge_branch(source, Some(review.digest()), None)
        .unwrap();
    assert_eq!(verdict(&s, line), Retired);
}

#[test]
fn an_unrelated_history_page_costs_the_same_for_one_or_fifty_children() {
    // Independent homes start with the same cold prefix for both walks.
    let measure = |count: u64, unrelated| {
        let (_home, s, subject) = world(&RamDisk::new(), clock());
        let batch = edit(&s, |d| {
            for index in 0..count {
                d.insert_keyed(&index.to_le_bytes(), part())?;
            }
            d.insert(Batch { count })
        });
        let line = s
            .act::<Edit, _>(Run::Fresh, batch.id(), None, |d| {
                Ok(d.ask::<BatchMeasurement>(batch)?.row())
            })
            .and_then(Acted::executed)
            .unwrap()
            .0;
        if unrelated {
            edit(&s, |d| d.set(subject, Part::COLOR, 3));
        }
        let (cost, _) = s
            .compute_job(
                budget(1_000_000, 1 << 24),
                CancellationSource::new().token(),
            )
            .unwrap()
            .run(|ctx| {
                assert!(matches!(ctx.snapshot().standing_with(line, ctx.work())?,
                    Some(Standing::Current(answer)) if *answer.value() == count * 7));
                Ok(ctx.work().ledger().work_units())
            })
            .unwrap();
        let last = Row::keyed(SCOPE, &(count - 1).to_le_bytes());
        edit(&s, |d| d.set(last, Part::LENGTH, 8));
        assert_eq!(verdict(&s, line), Retired);
        cost
    };
    let cost = |count| measure(count, true) - measure(count, false);
    let single = cost(1);
    assert!(single > 1);
    assert_eq!(single, cost(50));
}
