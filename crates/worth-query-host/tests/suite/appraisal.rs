//! An appraisal is read back by row id alone. Nothing keeps the producer,
//! its cached output, the asking pin or a line handle alive.
mod reuse;

use super::fixture::{
    answered, clock, config_at, grant, principal, EDITED_ELSEWHERE, HOME, OWNER, SCOPE, VIEWER,
};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, EvidenceRef, ExactSum, FoldLaw, IndexProbe,
    RebacPolicy, Reduced, SpatialBox, Timestamp, WorthAction, WorthFold, WorthMultikeyIndex,
    WorthProducer, WorthQuery, WorthSchema,
};
use worth_query_host::{
    Acted, BackupArchive, BackupRequest, Confined, CursorKey, DirectoryMode, Draft, Error,
    GrantTarget, Home, HomeBuilder, HomeConfig, HomeId, PinnedSnapshot, RamDisk, RamMedia,
    RecoveryLimits, Run, Session, Standing, MAIN,
};

#[derive(WorthSchema)]
#[worth(entity = "bank.property")]
pub struct Property {
    #[worth(sensitive)]
    size: u64,
    note: u64,
    area: SpatialBox<2>,
    #[worth(valid_until)]
    until: Timestamp,
}

#[derive(WorthSchema)]
#[worth(entity = "bank.office")]
pub struct Office {
    number: u64,
}

#[derive(WorthMultikeyIndex)]
#[worth(index = "bank.areas", on = Property, spatial(area))]
pub struct Areas;

#[derive(WorthSchema)]
#[worth(relation = "bank.neighbor", from = Property, to = Property, acyclic)]
pub struct Neighbor;

/// A property and all those reached from it.
#[derive(WorthFold)]
#[worth(fold = "bank.adjoining", along = Neighbor, node(Property::NOTE), summary = ExactSum<u8>)]
pub struct Adjoining;
impl FoldLaw for Adjoining {
    fn node(_: AdjoiningNode) -> ExactSum<u8> {
        ExactSum::of(1)
    }
}

#[derive(WorthProducer)]
#[worth(producer = "bank.price", evaluation = fresh, question = EntityRef<Property>, output = u64, reads(Property::SIZE), memo(Property::SIZE))]
pub struct Price;

#[derive(WorthProducer)]
#[worth(producer = "bank.count", evaluation = fresh, question = EntityRef<Property>, output = Availability, reads(Property::AREA), probes(Areas), memo(Property::AREA))]
pub struct Count;
pub type Availability = Option<u64>;

#[derive(WorthProducer)]
#[worth(producer = "bank.district", evaluation = fresh, question = EntityRef<Property>, output = u64, reads(Property::NOTE), folds(Adjoining))]
pub struct District;

#[derive(WorthSchema)]
#[worth(entity = "bank.appraisal", answers = Price)]
pub struct Appraisal {
    pub property: EntityRef<Property>,
    #[worth(evidence)]
    pub asked: EvidenceRef<Price>,
    #[worth(answer)]
    pub value: Option<u64>,
}

#[derive(WorthSchema)]
#[worth(entity = "bank.nearby", answers = Count)]
pub struct Nearby {
    pub property: EntityRef<Property>,
    #[worth(evidence)]
    pub asked: EvidenceRef<Count>,
    #[worth(answer)]
    pub value: Option<u64>,
}

#[derive(WorthSchema)]
#[worth(entity = "bank.survey", answers = District)]
pub struct Survey {
    pub property: EntityRef<Property>,
    #[worth(evidence)]
    pub asked: EvidenceRef<District>,
    #[worth(answer)]
    pub value: Option<u64>,
}

/// Disclosed by the offices it names, so a move of one can hide it.
#[derive(WorthSchema)]
#[worth(entity = "bank.filing", witnessed)]
pub struct Filing {
    number: u64,
}

#[derive(WorthQuery)]
#[worth(query = "bank.filings", from = Filing, public, order_by(number))]
pub struct Filings;

#[derive(WorthProducer)]
#[worth(producer = "bank.filed", evaluation = fresh, question = EntityRef<Property>, output = u64, reads(Property::NOTE, Filing::NUMBER), memo(Filing::NUMBER))]
pub struct Filed;

#[derive(WorthSchema)]
#[worth(entity = "bank.search", answers = Filed)]
pub struct Search {
    pub property: EntityRef<Property>,
    #[worth(evidence)]
    pub asked: EvidenceRef<Filed>,
    #[worth(answer)]
    pub value: Option<u64>,
}

/// A second hop distinguishes direct from recursive question evidence.
#[derive(WorthProducer)]
#[worth(producer = "bank.estimate", evaluation = fresh, question = EntityRef<Property>, output = u64, uses(Price))]
pub struct Estimate;

#[derive(WorthProducer)]
#[worth(producer = "bank.quote", evaluation = fresh, question = EntityRef<Property>, output = u64, reads(Property::SIZE), memo(Property::SIZE), uses(Estimate))]
pub struct Quote;

#[derive(WorthSchema)]
#[worth(entity = "bank.offer", answers = Quote)]
pub struct Offer {
    pub property: EntityRef<Property>,
    #[worth(evidence)]
    pub asked: EvidenceRef<Quote>,
    #[worth(answer)]
    pub value: Option<u64>,
}

#[derive(WorthAction)]
#[worth(
    action = "bank.edit",
    writes(Property, Appraisal, Nearby, Survey, Office, Filing, Search, Offer)
)]
pub struct Edit {}

worth_program! {
    pub struct Bank;
    name: "bank", entities: [Property, Appraisal, Nearby, Survey, Office, Filing, Search, Offer],
    relations: [Neighbor], indexes: [Areas], folds: [Adjoining], actions: [Edit], queries: [Filings],
    producers: [Price, Count, District, Filed, Estimate, Quote],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

type Lot = EntityRef<Property>;
type Row = EntityRef<Appraisal>;

fn price<W>(c: &Confined<'_, Bank, W>, lot: Lot) -> Result<u64, Error> {
    let size = c.field(lot, Property::SIZE)?.present();
    Ok(2 * size.ok_or(Error::NotFound(lot.id()))?)
}

/// The bank with every question it may be asked.
fn builder(disk: &RamDisk, config: HomeConfig) -> HomeBuilder<Bank> {
    installed(Home::builder(RamMedia::new(disk), config))
}

fn installed(bank: HomeBuilder<Bank>) -> HomeBuilder<Bank> {
    bank.recipe::<Price>(|c, lot| Ok(price(c, *lot)?))
        .recipe::<Count>(|c, _| {
            let window = SpatialBox::new([0.; 2], [2.; 2]).map_err(Error::from)?;
            let window = IndexProbe::overlapping(window).map_err(Error::from)?;
            Ok(c.probe_ids::<Areas>(&window)?.is_empty().then_some(0))
        })
        .recipe::<District>(|c, lot| {
            let adjoining = c.folded::<Adjoining>(*lot)?;
            Ok(u64::from(adjoining == Reduced::Complete(ExactSum::of(1))))
        })
        .recipe::<Filed>(|c, _| Ok(c.query_all(Filings)?.len() as u64))
        .recipe::<Estimate>(|c, lot| Ok(answered(c.ask::<Price>(lot)?)))
        .recipe::<Quote>(|c, lot| Ok(answered(c.ask::<Estimate>(lot)?)))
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
    time: std::sync::Arc<worth_query_host::ManualClock>,
) -> (Home<Bank>, Session<Bank>, Lot) {
    world_with(disk, config_at(time))
}

fn world_with(disk: &RamDisk, config: HomeConfig) -> (Home<Bank>, Session<Bank>, Lot) {
    let home = builder(disk, config).open().unwrap().0;
    let s = home.session(principal(&home, "owner", OWNER)).unwrap();
    let lot = s
        .act::<Edit, _>(Run::Fresh, s.principal(), None, |d| d.insert(property()))
        .and_then(Acted::executed)
        .unwrap()
        .0;
    (home, s, lot)
}

fn edit<T>(
    s: &Session<Bank>,
    lot: Lot,
    f: impl FnMut(&mut Draft<'_, Bank, Edit>) -> Result<T, Error>,
) -> T {
    s.act::<Edit, _>(Run::Fresh, lot.id(), None, f)
        .and_then(Acted::executed)
        .unwrap()
        .0
}

fn ask(s: &Session<Bank>, lot: Lot) -> Row {
    edit(s, lot, |d| Ok(d.ask::<Appraisal>(lot)?.row()))
}

fn current(pin: &PinnedSnapshot<Bank>, row: Row) -> worth_query_host::CommitId {
    let Some(Standing::Current(price)) = pin.standing(row).unwrap() else {
        panic!("expected current")
    };
    assert_eq!(*price.value(), 14);
    price.asked_on()
}

fn retired(pin: &PinnedSnapshot<Bank>, row: Row) {
    let Some(Standing::Retired(price)) = pin.standing(row).unwrap() else {
        panic!("expected retired")
    };
    assert_eq!(price.historical(), Some(&14));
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
    home.checkpoint().unwrap();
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
        let receipt = home.storage().backup(&mut archive, request).unwrap();
        let base = archive.verify(receipt.id, limits).unwrap();
        assert_eq!(base.inspect(&release, limits).unwrap().cut, receipt.cut);
        let config = HomeConfig::new(
            HomeId::from_bytes([5; 16]),
            clock(),
            CursorKey::new([9; 32]),
        );
        let child = path.with_extension("child");
        let child = Home::directory(child, DirectoryMode::CreateOnly, config);
        let (child, _) = installed(child)
            .recovery_source(HOME, deployment)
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
    let row = edit(&s, lot, |d| Ok(d.ask::<Nearby>(lot)?.row()));
    edit(&s, lot, |d| d.set(other, Property::AREA, area(3.)));
    assert!(
        matches!(s.pin().unwrap().standing(row).unwrap(), Some(Standing::Current(n)) if *n.value() == 0)
    );
    edit(&s, lot, |d| d.set(other, Property::AREA, area(2.)));
    let pending = edit(&s, lot, |d| Ok(d.ask::<Nearby>(lot)?.row()));
    assert!(matches!(
        s.pin().unwrap().standing(pending).unwrap(),
        Some(Standing::Open)
    ));
    edit(&s, lot, |d| d.set(other, Property::AREA, area(10.)));
    assert!(matches!(
        s.pin().unwrap().standing(row).unwrap(),
        Some(Standing::Retired(_))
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
    let all = edit(&s, lot, |d| Ok(d.ask::<Survey>(lot)?.row()));
    assert!(matches!(
        s.pin().unwrap().standing(all).unwrap(),
        Some(Standing::Current(_))
    ));
    edit(&s, lot, |d| d.move_scope(other, EDITED_ELSEWHERE[0]));
    let pin = s.pin().unwrap();
    current(&pin, field);
    assert!(matches!(
        pin.standing(all).unwrap(),
        Some(Standing::Retired(_))
    ));
}

#[test]
fn answer_requires_every_input_right_and_the_original_line() {
    let (home, s, lot) = world(&RamDisk::new());
    let fork = s.branches().create("other").unwrap();
    let row = ask(&s, lot);
    let asking = s.pin().unwrap().commit();
    let viewer = home.session(principal(&home, "reader", VIEWER)).unwrap();
    let pin = viewer.pin().unwrap();
    assert!(pin.exists(lot).unwrap());
    assert!(pin.standing(row).unwrap().is_none());
    assert!(pin
        .standing(Row::keyed(SCOPE, b"absent"))
        .unwrap()
        .is_none());
    grant(
        &home,
        ("more", viewer.principal()),
        OWNER,
        GrantTarget::Scope(SCOPE),
    );
    current(&viewer.pin().unwrap(), row);
    s.branches().switch(fork).unwrap();
    assert!(s.pin().unwrap().standing(row).unwrap().is_none());
    s.branches().cherry_pick(asking).unwrap();
    assert!(s.pin().unwrap().standing(row).unwrap().is_none());
    s.branches().switch(MAIN).unwrap();
    current(&s.pin().unwrap(), row);
}

#[test]
fn a_draft_cannot_change_what_it_asked_or_relied_on() {
    let (_home, s, lot) = world(&RamDisk::new());
    let row = ask(&s, lot);
    for ask_again in [true, false] {
        let before = s.pin().unwrap().commit();
        let result = s.act::<Edit, _>(Run::Fresh, lot.id(), None, |d| {
            if ask_again {
                d.ask::<Appraisal>(lot)?;
            } else {
                assert_eq!(d.rely_on(row)?, 14);
            }
            d.set(lot, Property::SIZE, 8)
        });
        assert!(
            matches!(result, Err(Error::Relational(ref err)) if matches!(**err, worth_relational::Error::AskedThenChanged)),
            "{result:?}"
        );
        assert_eq!(s.pin().unwrap().commit(), before);
    }
    edit(&s, lot, |d| {
        let price = d.rely_on(row)?;
        d.set(lot, Property::NOTE, price)
    });
    assert_eq!(s.pin().unwrap().view(row).unwrap(), lot);
}

#[test]
fn the_authority_clock_expires_an_answer_without_a_commit() {
    let time = clock();
    let (_home, s, lot) = world_at(&RamDisk::new(), time.clone());
    let row = ask(&s, lot);
    let pin = s.pin().unwrap();
    current(&pin, row);
    time.advance(std::time::Duration::from_secs(89)).unwrap();
    assert!(
        matches!(pin.standing(row).unwrap(), Some(Standing::Expired { at }) if at == property().until)
    );
    assert_eq!(pin.commit(), s.pin().unwrap().commit());
}
