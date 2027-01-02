//! A field, a negative point lookup and an empty region, recorded by a
//! installed recipe. No reconstructed write lists or mock comparisons.
use super::fixture::{
    budget, clock, config_at, grant, principal, Interlude, EDITED_ELSEWHERE, OWNER, SCOPE,
};
use std::sync::Arc;
use std::time::Duration;
use worth_query_decl::lowering::{Declares, Entity, FoldLaw, Producer, Whole, WorthAnswer};
use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, CanonicalF64, EntityRef, EvidenceRef,
    ExactSum, RebacPolicy, ScopeKey, SpatialBox, Timestamp, WorthBinaryValue, WorthEntity,
    WorthFold, WorthIndex, WorthKey,
};
use worth_query_host::{Draft, Error, GrantTarget, Home, Session, Standing, MAIN};
use worth_query_open::{ManualClock, RamDisk, RamMedia};
use worth_query_ops::CancellationSource;
use worth_query_ops::ReadHeadOpsExt;
use worth_query_ops::StandingVerdict;
use StandingVerdict::{Current, Expired, ForeignLine, Retired};

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthKey)]
#[worth(name = "inspection.text_key", version = 1, life = owner)]
pub struct TextKey(pub BoundedString<32>);

pub fn text(s: &str) -> BoundedString<32> {
    BoundedString::new(s).unwrap()
}

#[derive(WorthEntity)]
#[worth(name = "inspection.part", keyed = TextKey)]
pub struct Part {
    length: u64,
    color: u64,
    area: SpatialBox<2>,
    #[worth(valid_until)]
    until: Option<Timestamp>,
}

#[derive(WorthIndex)]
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

#[worth_query_decl::question(name = "inspection.measure", question = EntityRef<Part>, output = u64, memo(Part::LENGTH, Part::AREA), probes(Nearby))]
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

#[worth_query_decl::question(name = "inspection.batch_length", question = EntityRef<Batch>, output = u64, memo(Batch::COUNT), uses(Measure))]
pub struct BatchLength;
#[worth_query_decl::question(name="inspection.batch_standing",question=EntityRef<Batch>,output=bool,memo=none)]
pub struct BatchStanding;

/// Reading a relation also observes its ends, so they live apart from the
/// part that stores the evidence.
#[derive(WorthEntity)]
#[worth(name = "inspection.station", keyed = TextKey)]
pub struct Station {
    number: u64,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "inspection.link", from = Station, to = Station, acyclic)]
pub struct Link;

#[derive(WorthFold)]
#[worth(name = "inspection.joined", along = Link, node(Station::NUMBER), summary = ExactSum<u8>, custom_law)]
pub struct Joined;
impl FoldLaw for Joined {
    fn node(_: JoinedNode) -> ExactSum<u8> {
        ExactSum::of(1)
    }
}

/// Reads every link, none of which joins a part.
#[worth_query_decl::question(name = "inspection.links", question = EntityRef<Part>, output = u64, folds(Joined))]
pub struct Links;

#[derive(Clone, Debug, PartialEq, Eq, WorthBinaryValue)]
#[worth(name = "inspection.op")]
#[repr(u8)]
pub enum InspectOp {
    InsertPart = 1,
    InsertPartKeyed {
        key: BoundedString<32>,
    } = 2,
    DeletePart {
        row: EntityRef<Part>,
    } = 3,
    SetPartLength {
        row: EntityRef<Part>,
        length: u64,
    } = 4,
    SetPartColor {
        row: EntityRef<Part>,
        color: u64,
    } = 5,
    SetPartArea {
        row: EntityRef<Part>,
        x: CanonicalF64,
    } = 6,
    MovePartScope {
        row: EntityRef<Part>,
        scope: u64,
    } = 7,
    RequestMeasurement {
        row: EntityRef<Part>,
    } = 8,
    RequestConnections {
        row: EntityRef<Part>,
    } = 9,
    SeedBatch {
        count: u64,
    } = 10,
    RequestBatchMeasurement {
        batch: EntityRef<Batch>,
    } = 11,
    SetBatchCount {
        batch: EntityRef<Batch>,
        count: u64,
    } = 12,
    InsertPermanentPart = 13,
}

pub type InspectionIdentities = (
    (
        worth_query_decl::BoundedVec<EntityRef<Part>, 4096>,
        worth_query_decl::BoundedVec<EntityRef<Measurement>, 4096>,
        worth_query_decl::BoundedVec<EntityRef<Connections>, 4096>,
    ),
    (
        worth_query_decl::BoundedVec<EntityRef<Batch>, 4096>,
        worth_query_decl::BoundedVec<EntityRef<BatchMeasurement>, 4096>,
    ),
);
#[derive(Debug, Default)]
pub struct EditOut {
    pub parts: worth_query_decl::BoundedVec<EntityRef<Part>, 4096>,
    pub measurements: worth_query_decl::BoundedVec<EntityRef<Measurement>, 4096>,
    pub connections: worth_query_decl::BoundedVec<EntityRef<Connections>, 4096>,
    pub batches: worth_query_decl::BoundedVec<EntityRef<Batch>, 4096>,
    pub batch_measurements: worth_query_decl::BoundedVec<EntityRef<BatchMeasurement>, 4096>,
}
impl From<InspectionIdentities> for EditOut {
    fn from(
        ((parts, measurements, connections), (batches, batch_measurements)): InspectionIdentities,
    ) -> Self {
        Self {
            parts,
            measurements,
            connections,
            batches,
            batch_measurements,
        }
    }
}

#[worth_query_host::action(
    name = "inspection.edit",
    writes(Part, Measurement, Connections, Batch, BatchMeasurement)
)]
pub fn edit(
    d: &mut Draft<'_, Inspection, Edit>,
    op: InspectOp,
) -> Result<InspectionIdentities, Error> {
    let mut out = EditOut::default();
    match op {
        InspectOp::SetBatchCount { batch, count } => d.set(batch, Batch::COUNT, count)?,
        InspectOp::InsertPermanentPart => out.parts.try_push(d.insert(Part {
            until: None,
            ..part()
        })?)?,
        InspectOp::InsertPart => out.parts.try_push(d.insert(part())?)?,
        InspectOp::InsertPartKeyed { key } => {
            out.parts.try_push(d.insert_keyed(&TextKey(key), part())?)?;
        }
        InspectOp::DeletePart { row } => d.delete(row)?,
        InspectOp::SetPartLength { row, length } => d.set(row, Part::LENGTH, length)?,
        InspectOp::SetPartColor { row, color } => d.set(row, Part::COLOR, color)?,
        InspectOp::SetPartArea { row, x } => d.set(row, Part::AREA, area(x.to_f64()))?,
        InspectOp::MovePartScope { row, scope } => {
            d.move_scope(row, ScopeKey::__from_raw_storage(scope))?;
        }
        InspectOp::RequestMeasurement { row } => {
            out.measurements
                .try_push(d.request_answer::<Measurement>(row)?.row())?;
        }
        InspectOp::RequestConnections { row } => {
            out.connections
                .try_push(d.request_answer::<Connections>(row)?.row())?;
        }
        InspectOp::SeedBatch { count } => {
            for index in 0..count {
                d.insert_keyed(&TextKey(text(&format!("p{index}"))), part())?;
            }
            out.batches.try_push(d.insert(Batch { count })?)?;
        }
        InspectOp::RequestBatchMeasurement { batch } => {
            out.batch_measurements
                .try_push(d.request_answer::<BatchMeasurement>(batch)?.row())?;
        }
    }
    Ok((
        (out.parts, out.measurements, out.connections),
        (out.batches, out.batch_measurements),
    ))
}

#[worth_query_host::action(name = "inspection.request_measurement", subject = row, writes(Measurement))]
pub fn request_measurement(
    d: &mut Draft<'_, Inspection, RequestMeasurement>,
    row: EntityRef<Part>,
) -> Result<EntityRef<Measurement>, Error> {
    Ok(d.request_answer::<Measurement>(row)?.row())
}

#[worth_query_host::action(name = "inspection.request_connections", subject = row, writes(Connections))]
pub fn request_connections(
    d: &mut Draft<'_, Inspection, RequestConnections>,
    row: EntityRef<Part>,
) -> Result<EntityRef<Connections>, Error> {
    Ok(d.request_answer::<Connections>(row)?.row())
}

#[worth_query_host::action(name = "inspection.request_batch_measurement", subject = batch, writes(BatchMeasurement))]
pub fn request_batch_measurement(
    d: &mut Draft<'_, Inspection, RequestBatchMeasurement>,
    batch: EntityRef<Batch>,
) -> Result<EntityRef<BatchMeasurement>, Error> {
    Ok(d.request_answer::<BatchMeasurement>(batch)?.row())
}

worth_program! {
    pub struct Inspection;
    name: "inspection",
    resources: [Interlude],

    declare: [current_answer::SyncValue, current_answer::ErpSync, current_answer::RequestSync, current_answer::MarkSync, current_answer::SyncStatus, current_answer::StatusReport, current_answer::RequestReport, Nearby, Part, Station, Measurement, Connections, Batch, BatchMeasurement, Edit, RequestMeasurement, RequestConnections, RequestBatchMeasurement, Joined, Measure, Links, BatchLength, BatchStanding, Link],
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
        until: Some(Timestamp::from_unix_micros(1_000_002)),
    }
}

pub fn apply(s: &Editor, op: InspectOp) -> EditOut {
    s.act(Edit { op }).unwrap().into()
}

fn open(disk: &RamDisk, time: Arc<ManualClock>) -> Home<Inspection> {
    open_with_pause(disk, time, Default::default())
}

fn open_with_pause(disk: &RamDisk, time: Arc<ManualClock>, pause: Interlude) -> Home<Inspection> {
    worth_query_open::HomeBuilder::new(RamMedia::new(disk), config_at(time))
        .provide(pause)
        .bind_recipe::<current_answer::SyncValue>(|c, subject| {
            let overrides = c.probe_ids::<Nearby>(area(0.))?;
            let source = overrides.first().unwrap_or(subject);
            Ok(c.field(*source, Part::LENGTH)?.present().unwrap())
        })
        .bind_recipe::<current_answer::SyncStatus>(|c, row| {
            Ok(c.current_answer::<current_answer::ErpSync>(*row)?
                .map_or(0, |answer| answer.value))
        })
        .bind_recipe::<Measure>(|c, asked| {
            {
                assert!(!c.exists(Row::keyed(SCOPE, &TextKey(text("missing"))).unwrap())?);
                let beside = area(0.);
                assert!(c.probe_ids::<Nearby>(beside)?.is_empty());
            }
            Ok(c.field(*asked, Part::LENGTH)?.present().unwrap())
        })
        .bind_recipe::<BatchStanding>(|c, row| {
            Ok(c.current_answer::<BatchMeasurement>(*row)?.is_some())
        })
        .bind_recipe::<BatchLength>(|c, batch| {
            let mut total = 0;
            let count = c.field(*batch, Batch::COUNT)?.present().unwrap();
            for index in 0..count {
                let part = Row::keyed(SCOPE, &TextKey(text(&format!("p{index}")))).unwrap();
                total += crate::suite::one_job::answered(c.ask::<Measure>(&part)?);
            }
            Ok(total)
        })
        .bind_recipe::<Links>(|c, _| {
            let nowhere = EntityRef::<Station>::keyed(SCOPE, &TextKey(text("nowhere"))).unwrap();
            Ok(u64::from(c.fold::<Joined>(nowhere)? == Whole::Undisclosed))
        })
        .open()
        .unwrap()
        .0
}

fn world(disk: &RamDisk, time: Arc<ManualClock>) -> (Home<Inspection>, Editor, Row) {
    let home = open(disk, time);
    let s = home.session(principal(&home, "owner", OWNER)).unwrap();
    let row = apply(&s, InspectOp::InsertPart).parts[0];
    (home, s, row)
}

fn ask(s: &Editor, row: Row) -> EntityRef<Measurement> {
    s.act(RequestMeasurement { row }).unwrap()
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
    apply(&s, InspectOp::SetPartLength { row, length: 9 });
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
        apply(&s, InspectOp::SetPartColor { row, color });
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
    apply(&s, InspectOp::SetPartLength { row, length: 9 });
    apply(&s, InspectOp::SetPartLength { row, length: 7 });
    s.branches().switch(MAIN).unwrap();
    apply(&s, InspectOp::SetPartColor { row, color: 4 });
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
    apply(&s, InspectOp::SetPartColor { row, color: 4 });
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
        apply(&s, InspectOp::SetPartLength { row, length: 8 });
    } else {
        apply(&s, InspectOp::SetPartColor { row, color: 2 });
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
    apply(s, InspectOp::InsertPart).parts[0]
}

fn ask_links(s: &Editor, row: Row) -> EntityRef<Connections> {
    s.act(RequestConnections { row }).unwrap()
}

mod current_answer;
mod history_evidence;

#[test]
fn selected_answer_is_never_reused_on_a_merge_candidate() {
    use crate::suite::one_job::{AskOnce, SaveOnce};
    for warm in [false, true] {
        let (home, s, row) = world(&RamDisk::new(), clock());
        let batch = apply(&s, InspectOp::SeedBatch { count: 0 }).batches[0];
        s.act(RequestBatchMeasurement { batch }).unwrap();
        let fork = s.branches().create("other").unwrap();
        s.branches().switch(fork).unwrap();
        apply(&s, InspectOp::SetPartColor { row, color: 3 });
        s.branches().switch(MAIN).unwrap();
        if warm {
            assert!(home
                .save::<BatchStanding>(&s.pin().unwrap(), batch)
                .unwrap());
        }
        let review = s
            .branches()
            .review(worth_query_host::ReviewTarget::Merge(fork))
            .unwrap();
        let preview = review.with_candidate(|c| c.once::<BatchStanding>(batch));
        assert!(preview.is_err(), "warm={warm} {preview:?}");
    }
}
