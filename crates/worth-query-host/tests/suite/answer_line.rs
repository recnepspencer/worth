//! A field, a negative point lookup and an empty region, recorded by a
//! installed recipe. No reconstructed write lists or mock comparisons.
use super::fixture::{budget, clock, config_at, grant, principal, EDITED_ELSEWHERE, OWNER, SCOPE};
use crate::suite::one_job::{on_pin, taken};
use std::sync::Arc;
use std::time::Duration;
use worth_query_decl::{
    worth_program, BranchAuthorization, Declares, EntityRef, ExactSum, FoldLaw, NoRefusal,
    Producer, RebacPolicy, Reduced, SpatialBox, Timestamp, WorthAction, WorthBinaryValue,
    WorthFold, WorthMultikeyIndex, WorthProducer, WorthQuestion, WorthRecipe, WorthSchema,
};
use worth_query_host::Stop;
use worth_query_host::{
    Acted, AnswerLine, CancellationSource, Draft, EntityId, Error, ExecutionStop, GrantTarget,
    Home, IndexProbe, ManualClock, PinnedSnapshot, RamDisk, RamMedia, Run, Session,
    StandingVerdict, MAIN,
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
    result: u64,
    evidence: [u8; 32],
}

#[derive(WorthMultikeyIndex)]
#[worth(index = "inspection.nearby", on = Part, spatial(area))]
pub struct Nearby;

/// The length of a part, asked of it `alone` or once nothing is found
/// beside it.
#[derive(Clone, Copy, WorthBinaryValue)]
#[worth(namespace = "inspection.length_of")]
pub struct LengthOf {
    part: Row,
    alone: bool,
}

impl WorthQuestion for LengthOf {
    fn about(&self) -> Option<EntityId> {
        Some(self.part.id())
    }
}

#[derive(WorthProducer)]
#[worth(producer = "inspection.measure", evaluation = fresh, question = LengthOf, output = u64, reads(Part::{LENGTH, AREA}), memo(Part::LENGTH, Part::AREA), probes(Nearby), publishes = Part::EVIDENCE)]
pub struct Measure;

#[derive(Clone, WorthBinaryValue)]
#[worth(namespace = "inspection.batch")]
pub struct Batch {
    subject: Row,
    parts: Vec<Row>,
}
impl WorthQuestion for Batch {
    fn about(&self) -> Option<EntityId> {
        Some(self.subject.id())
    }
}
#[derive(WorthProducer)]
#[worth(producer = "inspection.batch_length", evaluation = fresh, question = Batch, output = u64, uses(Measure), publishes = Part::EVIDENCE)]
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
#[worth(producer = "inspection.links", evaluation = fresh, question = EntityRef<Part>, output = u64, folds(Joined), publishes = Part::EVIDENCE)]
pub struct Links;

#[derive(WorthAction)]
#[worth(action = "inspection.edit", writes(Part))]
pub struct Edit {}

worth_program! {
    pub struct Inspection;
    name: "inspection", entities: [Part, Station], relations: [Link], indexes: [Nearby], folds: [Joined], actions: [Edit], producers: [Measure, Links, BatchLength],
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
        result: 0,
        evidence: [0; 32],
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
            if !asked.alone {
                assert!(!c.exists(Row::keyed(SCOPE, b"missing"))?);
                let beside = IndexProbe::overlapping(area(0.)).map_err(Error::from)?;
                assert!(c.probe_ids::<Nearby>(&beside)?.is_empty());
            }
            Ok(c.field(asked.part, Part::LENGTH)?.present().unwrap())
        })
        .recipe::<BatchLength>(|c, batch| {
            let mut total = 0;
            for &part in &batch.parts {
                total += crate::suite::one_job::answered(
                    c.ask::<Measure>(&LengthOf { part, alone: true })?,
                );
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

fn record(pin: &PinnedSnapshot<Inspection>, part: Row) -> (u64, AnswerLine) {
    recorded::<Measure>(pin, &LengthOf { part, alone: false })
}

fn recorded<W: WorthRecipe<Output = u64, Refusal = NoRefusal>>(
    pin: &PinnedSnapshot<Inspection>,
    question: &W::Question,
) -> (u64, AnswerLine)
where
    Inspection: Declares<Producer, W>,
{
    let (answer, line) = on_pin(pin, |job| job.record_answer_line::<W>(question)).unwrap();
    (taken(answer), line)
}

fn publish(s: &Editor, row: Row, result: u64, line: &AnswerLine) {
    edit(s, |d| {
        d.set(row, Part::RESULT, result)?;
        d.set(row, Part::EVIDENCE, line.evidence_stamp())
    });
}

fn ask(s: &Editor, row: Row) -> AnswerLine {
    let (result, line) = record(&s.pin().unwrap(), row);
    publish(s, row, result, &line);
    line
}

fn check(s: &Editor, line: &mut AnswerLine, units: u64) -> Result<(StandingVerdict, u64), Error> {
    s.compute_job(budget(units, 1 << 24), CancellationSource::new().token())?
        .run(|ctx| {
            let result = ctx.snapshot().answer_standing(line, ctx.work())?;
            Ok((result, ctx.work().ledger().work_units()))
        })
        .map(|(answer, _)| answer)
}

fn verdict(s: &Editor, line: &mut AnswerLine) -> StandingVerdict {
    check(s, line, 1_000_000).unwrap().0
}

#[test]
fn revert_preserves_retirement_across_checkpoint_crash_and_cold_pages() {
    let disk = RamDisk::new();
    let (home, s, row) = world(&disk, clock());
    let who = s.principal();
    let basis = s.pin().unwrap().commit();
    let mut line = ask(&s, row);
    assert_eq!(verdict(&s, &mut line), Current);
    edit(&s, |d| d.set(row, Part::LENGTH, 9));
    let changed = s.pin().unwrap().commit();
    assert_eq!(verdict(&s, &mut line), Retired);
    s.history().undo(&s.branch_head().unwrap()).unwrap();
    assert_eq!(verdict(&s, &mut line), Current);
    s.history().redo(&s.branch_head().unwrap()).unwrap();
    assert_eq!(verdict(&s, &mut line), Retired);
    home.checkpoint().unwrap();
    s.branches().revert_commit(changed).unwrap();
    assert_eq!(s.pin().unwrap().row(row).unwrap().length, 7);
    assert_eq!(verdict(&s, &mut line), Retired);
    line.evict();
    assert_eq!(verdict(&s, &mut line), Retired);
    drop((line, s, home));
    disk.crash();
    let home = open(&disk, clock());
    let s = home.session(who).unwrap();
    let (_, mut line) = record(&s.pin_at(basis).unwrap(), row);
    assert_eq!(s.pin().unwrap().row(row).unwrap().length, 7);
    assert_eq!(verdict(&s, &mut line), Retired);
}

#[test]
fn a_checked_prefix_saves_work_and_a_refusal_never_advances_it() {
    let (home, s, row) = world(&RamDisk::new(), clock());
    let mut line = ask(&s, row);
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
        check(&s, &mut line, 12).unwrap_err().interruption(),
        Some(Stop::Execution(ExecutionStop::BudgetExceeded))
    );
    let cancel = CancellationSource::new();
    let job = s
        .compute_job(budget(1000, 1 << 24), cancel.token())
        .unwrap();
    let error = job
        .run(|ctx| {
            cancel.cancel();
            ctx.snapshot().answer_standing(&mut line, ctx.work())
        })
        .unwrap_err();
    assert_eq!(
        error.interruption(),
        Some(Stop::Execution(ExecutionStop::Cancelled))
    );
    let (state, cold) = check(&s, &mut line, 1_000_000).unwrap();
    assert_eq!(state, Current);
    assert!(cold > count);
    assert_eq!(check(&s, &mut line, 1).unwrap(), (Current, 1));
    line.evict();
    assert_eq!(check(&s, &mut line, 1_000_000).unwrap(), (Current, cold));
}

#[test]
fn the_source_history_matters_even_when_the_merge_agrees_with_both_heads() {
    let (_home, s, row) = world(&RamDisk::new(), clock());
    let source = s.branches().create("source").unwrap();
    s.branches().switch(source).unwrap();
    let mut line = ask(&s, row);
    edit(&s, |d| d.set(row, Part::LENGTH, 9));
    edit(&s, |d| d.set(row, Part::LENGTH, 7));
    s.branches().switch(MAIN).unwrap();
    edit(&s, |d| d.set(row, Part::COLOR, 4));
    let review = s.branches().review(source).unwrap();
    s.branches()
        .merge_branch(source, Some(review.digest()), None)
        .unwrap();
    assert_eq!(verdict(&s, &mut line), Retired);
}

#[test]
fn the_clock_floor_expires_an_unprojected_deadline_on_reopen() {
    let disk = RamDisk::new();
    let time = clock();
    let (home, s, row) = world(&disk, time.clone());
    let who = s.principal();
    let mut line = ask(&s, row);
    time.advance(Duration::from_micros(2)).unwrap();
    assert_eq!(verdict(&s, &mut line), Expired);
    edit(&s, |d| d.set(row, Part::COLOR, 4));
    drop((s, home));
    disk.crash();
    let home = open(&disk, clock());
    assert_eq!(verdict(&home.session(who).unwrap(), &mut line), Expired);
}

fn merged(source_asks: bool, change: bool) -> StandingVerdict {
    let (_home, s, row) = world(&RamDisk::new(), clock());
    let other = s.branches().create("other").unwrap();
    if source_asks {
        s.branches().switch(other).unwrap();
    }
    let mut line = ask(&s, row);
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
    assert_eq!(pin.row(row).unwrap().result, 7);
    assert_eq!(pin.why_changed(row, Part::EVIDENCE, 2).unwrap().len(), 2);
    verdict(&s, &mut line)
}

#[test]
fn persisted_lines_match_the_lean_vector() {
    let mut seen = Vec::new();
    let (_home, s, row) = world(&RamDisk::new(), clock());
    let foreign = s.branches().create("elsewhere").unwrap();
    let mut line = ask(&s, row);
    let asking = s.pin().unwrap().commit();
    seen.push(verdict(&s, &mut line));
    edit(&s, |d| d.set(row, Part::COLOR, 1));
    edit(&s, |d| d.set(row, Part::AREA, area(4.)));
    seen.push(verdict(&s, &mut line));
    edit(&s, |d| d.set(row, Part::LENGTH, 8));
    edit(&s, |d| d.set(row, Part::LENGTH, 7));
    seen.push(verdict(&s, &mut line));
    line.evict();
    seen.push(verdict(&s, &mut line));
    s.branches().switch(foreign).unwrap();
    s.branches().cherry_pick(asking).unwrap();
    assert_eq!(s.pin().unwrap().row(row).unwrap().result, 7);
    seen.push(verdict(&s, &mut line));

    let (_home, s, row) = world(&RamDisk::new(), clock());
    let mut line = ask(&s, row);
    let inserted = edit(&s, |d| d.insert_keyed(b"missing", part()));
    assert_eq!(inserted, Row::keyed(SCOPE, b"missing"));
    edit(&s, |d| d.delete(inserted));
    seen.push(verdict(&s, &mut line));

    let (_home, s, row) = world(&RamDisk::new(), clock());
    let mut line = ask(&s, row);
    edit(&s, |d| d.set(row, Part::AREA, area(0.)));
    edit(&s, |d| d.set(row, Part::AREA, area(8.)));
    seen.push(verdict(&s, &mut line));
    seen.extend([
        merged(false, false),
        merged(true, false),
        merged(true, true),
    ]);

    let time = clock();
    let (_home, s, row) = world(&RamDisk::new(), time.clone());
    let mut line = ask(&s, row);
    for _ in 0..3 {
        time.advance(Duration::from_micros(1)).unwrap();
        seen.push(verdict(&s, &mut line));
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

#[test]
fn asking_again_after_retirement_can_publish_the_same_result() {
    let (_home, s, row) = world(&RamDisk::new(), clock());
    let mut first = ask(&s, row);
    edit(&s, |d| d.set(row, Part::LENGTH, 9));
    edit(&s, |d| d.set(row, Part::LENGTH, 7));
    assert_eq!(verdict(&s, &mut first), Retired);
    let mut again = ask(&s, row);
    assert_ne!(first.evidence_stamp(), again.evidence_stamp());
    assert_eq!(
        s.pin().unwrap().row(row).unwrap().evidence,
        again.evidence_stamp()
    );
    assert_eq!(s.pin().unwrap().row(row).unwrap().result, 7);
    assert_eq!(verdict(&s, &mut again), Current);
    again.evict();
    assert_eq!(verdict(&s, &mut again), Current);
}

#[test]
fn an_unmarked_or_wrongly_marked_child_cannot_establish_the_ask() {
    for stamp in [[0; 32], [1; 32]] {
        let (_home, s, row) = world(&RamDisk::new(), clock());
        let (result, mut line) = record(&s.pin().unwrap(), row);
        edit(&s, |d| {
            d.set(row, Part::RESULT, result)?;
            d.set(row, Part::EVIDENCE, stamp)
        });
        assert_eq!(verdict(&s, &mut line), ForeignLine);
        publish(&s, row, result, &line);
        assert_eq!(verdict(&s, &mut line), ForeignLine);
    }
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

fn ask_links(s: &Editor, row: Row) -> AnswerLine {
    let (result, mut line) = recorded::<Links>(&s.pin().unwrap(), &row);
    publish(s, row, result, &line);
    assert_eq!(verdict(s, &mut line), Current);
    line
}

#[test]
fn moving_scope_retires_a_whole_relation_observation() {
    let (home, s, row) = world(&RamDisk::new(), clock());
    let other = movable(&home, &s);
    let mut line = ask_links(&s, row);
    edit(&s, |d| d.move_scope(other, EDITED_ELSEWHERE[0]));
    assert_eq!(verdict(&s, &mut line), Retired);
}

#[test]
fn moving_an_unrelated_row_preserves_a_field_observation() {
    let (home, s, row) = world(&RamDisk::new(), clock());
    let other = movable(&home, &s);
    let alone = LengthOf {
        part: row,
        alone: true,
    };
    let (result, mut line) = recorded::<Measure>(&s.pin().unwrap(), &alone);
    publish(&s, row, result, &line);
    edit(&s, |d| d.move_scope(other, EDITED_ELSEWHERE[0]));
    assert_eq!(verdict(&s, &mut line), Current);
}

#[test]
fn imported_relation_evidence_crosses_the_epoch_from_the_source() {
    let (home, s, row) = world(&RamDisk::new(), clock());
    let other = movable(&home, &s);
    let source = s.branches().create("source").unwrap();
    s.branches().switch(source).unwrap();
    let mut line = ask_links(&s, row);
    s.branches().switch(MAIN).unwrap();
    edit(&s, |d| d.move_scope(other, EDITED_ELSEWHERE[0]));
    let review = s.branches().review(source).unwrap();
    s.branches()
        .merge_branch(source, Some(review.digest()), None)
        .unwrap();
    assert_eq!(verdict(&s, &mut line), Retired);
}

#[test]
fn an_unrelated_history_page_costs_the_same_for_one_or_fifty_children() {
    let cost = |count| {
        let (_home, s, subject) = world(&RamDisk::new(), clock());
        let parts: Vec<_> = edit(&s, |d| (0..count).map(|_| d.insert(part())).collect());
        let question = Batch { subject, parts };
        let (answer, mut line) = recorded::<BatchLength>(&s.pin().unwrap(), &question);
        assert_eq!(answer, count * 7);
        publish(&s, subject, answer, &line);
        let measure = |line: &mut AnswerLine| {
            let (status, cost) = check(&s, line, 1_000_000).unwrap();
            assert_eq!(status, Current);
            cost
        };
        let mut one = line.clone();
        let first = measure(&mut one);
        edit(&s, |d| d.set(subject, Part::COLOR, 3));
        let delta = measure(&mut line) - first;
        edit(&s, |d| {
            d.set(question.parts[count as usize - 1], Part::LENGTH, 8)
        });
        assert_eq!(verdict(&s, &mut line), Retired);
        delta
    };
    let single = cost(1);
    assert!(single > 1);
    assert_eq!(single, cost(50));
}
