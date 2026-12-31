//! An appraisal is read back by row id alone. Nothing keeps the producer,
//! its cached output, the asking pin or a line handle alive.
mod reuse;

use super::fixture::{
    answered, clock, config_at, grant, principal, EDITED_ELSEWHERE, HOME, OWNER, SCOPE, VIEWER,
};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, EvidenceRef, ExactSum, FoldLaw, IndexProbe,
    RebacPolicy, Reduced, SpatialBox, Timestamp, WorthAction, WorthEntity, WorthFold,
    WorthMultikeyIndex, WorthQuery,
};
use worth_query_host::{
    Acted, Confined, Draft, Error, GrantTarget, Home, HomeId, PinnedSnapshot, Run, Session,
    SnapshotRead, Standing, MAIN,
};
use worth_query_open::{
    CursorKey, DirectoryMode, HomeBuilder, HomeConfig, RamDisk, RamMedia, RecoveryLimits,
};
use worth_query_ops::{BackupArchive, BackupRequest};

#[derive(WorthEntity)]
#[worth(name = "bank.property")]
pub struct Property {
    #[worth(sensitive)]
    size: u64,
    note: u64,
    area: SpatialBox<2>,
    #[worth(valid_until)]
    until: Timestamp,
}

#[derive(WorthEntity)]
#[worth(name = "bank.office")]
pub struct Office {
    number: u64,
}

#[derive(WorthMultikeyIndex)]
#[worth(name = "bank.areas", on = Property, spatial(area))]
pub struct Areas;

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "bank.neighbor", from = Property, to = Property, acyclic)]
pub struct Neighbor;

/// A property and all those reached from it.
#[derive(WorthFold)]
#[worth(name = "bank.adjoining", along = Neighbor, node(Property::NOTE), summary = ExactSum<u8>)]
pub struct Adjoining;
impl FoldLaw for Adjoining {
    fn node(_: AdjoiningNode) -> ExactSum<u8> {
        ExactSum::of(1)
    }
}

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "bank.price", question = EntityRef<Property>, output = u64, reads(Property::SIZE), memo(Property::SIZE))]
pub struct Price;

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "bank.count", question = EntityRef<Property>, output = Availability, reads(Property::AREA), probes(Areas), memo(Property::AREA))]
pub struct Count;
pub type Availability = Option<u64>;

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "bank.district", question = EntityRef<Property>, output = u64, reads(Property::NOTE), folds(Adjoining))]
pub struct District;

#[derive(WorthEntity)]
#[worth(name = "bank.appraisal", answers = Price)]
pub struct Appraisal {
    pub property: EntityRef<Property>,
    #[worth(evidence)]
    pub asked: EvidenceRef<Price>,
    #[worth(answer)]
    pub value: Option<u64>,
}

#[derive(WorthEntity)]
#[worth(name = "bank.nearby", answers = Count)]
pub struct Nearby {
    pub property: EntityRef<Property>,
    #[worth(evidence)]
    pub asked: EvidenceRef<Count>,
    #[worth(answer)]
    pub value: Option<u64>,
}

#[derive(WorthEntity)]
#[worth(name = "bank.survey", answers = District)]
pub struct Survey {
    pub property: EntityRef<Property>,
    #[worth(evidence)]
    pub asked: EvidenceRef<District>,
    #[worth(answer)]
    pub value: Option<u64>,
}

/// Disclosed by the offices it names, so a move of one can hide it.
#[derive(WorthEntity)]
#[worth(name = "bank.filing", witnessed)]
pub struct Filing {
    number: u64,
}

#[derive(WorthQuery)]
#[worth(name = "bank.filings", from = Filing, public, order_by(number))]
pub struct Filings;

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "bank.filed", question = EntityRef<Property>, output = u64, reads(Property::NOTE, Filing::NUMBER), memo(Filing::NUMBER))]
pub struct Filed;

#[derive(WorthEntity)]
#[worth(name = "bank.search", answers = Filed)]
pub struct Search {
    pub property: EntityRef<Property>,
    #[worth(evidence)]
    pub asked: EvidenceRef<Filed>,
    #[worth(answer)]
    pub value: Option<u64>,
}

/// A second hop distinguishes direct from recursive question evidence.
#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "bank.estimate", question = EntityRef<Property>, output = u64, uses(Price))]
pub struct Estimate;

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "bank.quote", question = EntityRef<Property>, output = u64, reads(Property::SIZE), memo(Property::SIZE), uses(Estimate))]
pub struct Quote;

#[derive(WorthEntity)]
#[worth(name = "bank.offer", answers = Quote)]
pub struct Offer {
    pub property: EntityRef<Property>,
    #[worth(evidence)]
    pub asked: EvidenceRef<Quote>,
    #[worth(answer)]
    pub value: Option<u64>,
}

#[derive(WorthAction)]
#[worth(
    name = "bank.edit",
    writes(Property, Appraisal, Nearby, Survey, Office, Filing, Search, Offer)
)]
pub struct Edit {}

worth_program! {
    pub struct Bank;
    name: "bank", entities: [Property, Appraisal, Nearby, Survey, Office, Filing, Search, Offer],
    relations: [Neighbor], indexes: [Areas], folds: [Adjoining], actions: [Edit], queries: [Filings],
    recipes: [Price, Count, District, Filed, Estimate, Quote],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

type Lot = EntityRef<Property>;
type Row = EntityRef<Appraisal>;

fn price<W>(c: &Confined<'_, Bank, W>, lot: Lot) -> Result<u64, Error> {
    let size = c.field(lot, Property::SIZE)?.present();
    Ok(2 * size.ok_or_else(|| worth_query_host::Error::not_found_entity(lot.id()))?)
}

/// The bank with every question it may be asked.
fn builder(disk: &RamDisk, config: HomeConfig) -> HomeBuilder<Bank> {
    installed(worth_query_open::HomeBuilder::new(
        RamMedia::new(disk),
        config,
    ))
}

fn installed(bank: HomeBuilder<Bank>) -> HomeBuilder<Bank> {
    bank.bind_recipe::<Price>(|c, lot| Ok(price(c, *lot)?))
        .bind_recipe::<Count>(|c, _| {
            let window = SpatialBox::new([0.; 2], [2.; 2]).map_err(Error::from)?;
            let window = IndexProbe::overlapping(window).map_err(Error::from)?;
            Ok(c.probe_ids::<Areas>(&window)?.is_empty().then_some(0))
        })
        .bind_recipe::<District>(|c, lot| {
            let adjoining = c.fold::<Adjoining>(*lot)?;
            Ok(u64::from(adjoining == Reduced::Complete(ExactSum::of(1))))
        })
        .bind_recipe::<Filed>(|c, _| {
            Ok(c.query_with(Filings, worth_query_host::QueryOptions::All)?
                .into_rows()
                .len() as u64)
        })
        .bind_recipe::<Estimate>(|c, lot| Ok(answered(c.ask::<Price>(lot)?)))
        .bind_recipe::<Quote>(|c, lot| Ok(answered(c.ask::<Estimate>(lot)?)))
}

fn area(x: f64) -> SpatialBox<2> {
    SpatialBox::new([x; 2], [x + 1.; 2]).unwrap()
}

fn property() -> Property {
    Property {
        size: 7,
        note: 0,
        area: area(10.),
        until: Timestamp::from_unix_micros(90_000_000),
    }
}

fn world(disk: &RamDisk) -> (Home<Bank>, Session<Bank>, Lot) {
    world_at(disk, clock())
}

fn world_at(
    disk: &RamDisk,
    time: std::sync::Arc<worth_query_open::ManualClock>,
) -> (Home<Bank>, Session<Bank>, Lot) {
    world_with(disk, config_at(time))
}

fn world_with(disk: &RamDisk, config: HomeConfig) -> (Home<Bank>, Session<Bank>, Lot) {
    let home = builder(disk, config).open().unwrap().0;
    let s = home.session(principal(&home, "owner", OWNER)).unwrap();
    let lot = s
        .act(Run::fresh(s.principal(), Edit {}), |d, _| {
            d.insert(property())
        })
        .and_then(Acted::executed)
        .unwrap()
        .0;
    (home, s, lot)
}

fn edit<T>(
    s: &Session<Bank>,
    lot: Lot,
    mut f: impl FnMut(&mut Draft<'_, Bank, Edit>) -> Result<T, Error>,
) -> T {
    s.act(Run::fresh(lot, Edit {}), |draft, _| f(draft))
        .and_then(Acted::executed)
        .unwrap()
        .0
}

fn ask(s: &Session<Bank>, lot: Lot) -> Row {
    edit(s, lot, |d| Ok(d.request_answer::<Appraisal>(lot)?.row()))
}

fn current(pin: &PinnedSnapshot<Bank>, row: Row) -> worth_query_host::CommitId {
    let Some(Standing::Current { value, asked_on }) = pin.standing(row).unwrap() else {
        panic!("expected current")
    };
    assert_eq!(value, 14);
    asked_on
}

fn retired(pin: &PinnedSnapshot<Bank>, row: Row) {
    let Some(Standing::Retired { historical: price }) = pin.standing(row).unwrap() else {
        panic!("expected retired")
    };
    assert_eq!(price, Some(14));
}

#[test]
fn appraisal_through_history_and_cold_recovery() {
    let disk = RamDisk::new();
    let (home, s, lot) = world(&disk);
    let who = s.principal();
    let first = s.pin().unwrap().commit();
    let row = ask(&s, lot);
    edit(&s, lot, |d| d.set(lot, Property::NOTE, 1));
    assert_eq!(current(&s.pin().unwrap(), row), first);
    edit(&s, lot, |d| d.set(lot, Property::SIZE, 9));
    let changed = s.pin().unwrap().commit();
    retired(&s.pin().unwrap(), row);
    s.history().undo(&s.branch_head().unwrap()).unwrap();
    assert_eq!(current(&s.pin().unwrap(), row), first);
    s.history().redo(&s.branch_head().unwrap()).unwrap();
    retired(&s.pin().unwrap(), row);
    s.branches().revert_commit(changed).unwrap();
    retired(&s.pin().unwrap(), row);
    let second = s.pin().unwrap().commit();
    let again = ask(&s, lot);
    assert_ne!(again, row);
    assert_ne!(second, first);
    assert_eq!(current(&s.pin().unwrap(), again), second);
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    drop((s, home));
    disk.crash();
    let builder = builder(&disk, config_at(clock()));
    let deployment = [1; 32];
    let release = builder.installed_release(deployment).unwrap();
    let home = builder.open().unwrap().0;
    let pin = home.session(who).unwrap().pin().unwrap();
    retired(&pin, row);
    assert_eq!(current(&pin, again), second);
    super::directory_open::in_directory("appraisal", |path| {
        let mut archive = BackupArchive::create(path.with_extension("archive")).unwrap();
        let limits = RecoveryLimits::default();
        let request = BackupRequest {
            attempt: [3; 32],
            deployment,
            limits,
        };
        let receipt = worth_query_ops::OpsHome::new(&home)
            .backup(&mut archive, request)
            .unwrap();
        let base = archive.verify(receipt.id, limits).unwrap();
        assert_eq!(base.inspect(&release, limits).unwrap().cut, receipt.cut);
        let config = HomeConfig::new(
            HomeId::from_bytes([5; 16]),
            clock(),
            CursorKey::new([9; 32]),
        );
        let child = path.with_extension("child");
        let child =
            worth_query_open::HomeBuilder::directory(child, DirectoryMode::CreateOnly, config);
        let (child, _) = installed(child)
            .recovery_source(worth_query_open::RecoveryOptions::new(HOME, deployment))
            .restore_isolated(base)
            .unwrap();
        let restored = child.inspect(who).unwrap();
        retired(&restored, row);
        assert_eq!(current(&restored, again), second);
    });
}

#[test]
fn a_disjoint_move_preserves_an_empty_area_but_touching_its_edge_retires_it() {
    let (_home, s, lot) = world(&RamDisk::new());
    let other = edit(&s, lot, |d| d.insert(property()));
    let row = edit(&s, lot, |d| Ok(d.request_answer::<Nearby>(lot)?.row()));
    edit(&s, lot, |d| d.set(other, Property::AREA, area(3.)));
    assert!(
        matches!(s.pin().unwrap().standing(row).unwrap(), Some(Standing::Current { value: n, .. }) if n == 0)
    );
    edit(&s, lot, |d| d.set(other, Property::AREA, area(2.)));
    let pending = edit(&s, lot, |d| Ok(d.request_answer::<Nearby>(lot)?.row()));
    assert!(matches!(
        s.pin().unwrap().standing(pending).unwrap(),
        Some(Standing::Open)
    ));
    edit(&s, lot, |d| d.set(other, Property::AREA, area(10.)));
    assert!(matches!(
        s.pin().unwrap().standing(row).unwrap(),
        Some(Standing::Retired { .. })
    ));
}

#[test]
fn a_relation_epoch_crossing_retires_only_the_whole_reading() {
    let (home, s, lot) = world(&RamDisk::new());
    grant(
        &home,
        ("other", s.principal()),
        OWNER,
        GrantTarget::Scope(EDITED_ELSEWHERE[0]),
    );
    // No observation selects Office. Only the epoch can break the line.
    let other = edit(&s, lot, |d| d.insert(Office { number: 1 }));
    let field = ask(&s, lot);
    let all = edit(&s, lot, |d| Ok(d.request_answer::<Survey>(lot)?.row()));
    assert!(matches!(
        s.pin().unwrap().standing(all).unwrap(),
        Some(Standing::Current { .. })
    ));
    edit(&s, lot, |d| d.move_scope(other, EDITED_ELSEWHERE[0]));
    let pin = s.pin().unwrap();
    current(&pin, field);
    assert!(matches!(
        pin.standing(all).unwrap(),
        Some(Standing::Retired { .. })
    ));
}

mod authority;
