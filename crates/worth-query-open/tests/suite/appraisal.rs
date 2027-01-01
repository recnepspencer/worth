//! An appraisal is read back by row id alone. Nothing keeps the producer,
//! its cached output, the asking pin or a line handle alive.
mod reuse;

use super::fixture::{
    answered, clock, config_at, grant, principal, EDITED_ELSEWHERE, HOME, OWNER, SCOPE, VIEWER,
};
use worth_query_decl::lowering::{FoldLaw, Reduced};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, EvidenceRef, ExactSum, RebacPolicy, SpatialBox,
    Timestamp, WorthEntity, WorthFold, WorthIndex, WorthQuery,
};
use worth_query_host::{
    Confined, Draft, Error, GrantTarget, Home, HomeId, PinnedSnapshot, Session, SnapshotRead,
    Standing, MAIN,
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

#[derive(WorthIndex)]
#[worth(name = "bank.areas", on = Property, spatial(area))]
pub struct Areas;

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "bank.neighbor", from = Property, to = Property, acyclic)]
pub struct Neighbor;

/// A property and all those reached from it.
#[derive(WorthFold)]
#[worth(name = "bank.adjoining", along = Neighbor, node(Property::NOTE), summary = ExactSum<u8>, custom_law)]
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

#[derive(Clone, Debug, worth_query_decl::WorthBinaryValue)]
#[worth(name = "bank.edit_op")]
#[repr(u8)]
pub enum BankOp {
    InsertProperty = 1,
    SetNote {
        lot: Lot,
        note: u64,
    } = 2,
    SetSize {
        lot: Lot,
        size: u64,
    } = 3,
    SetArea {
        lot: Lot,
        x: worth_query_decl::CanonicalF64,
    } = 4,
    InsertOffice {
        number: u64,
    } = 5,
    MoveOfficeScope {
        office: EntityRef<Office>,
        scope: u64,
    } = 6,
    DeleteOffice {
        office: EntityRef<Office>,
    } = 7,
    InsertFilingWitnessed {
        office: EntityRef<Office>,
        number: u64,
    } = 8,
    RequestAppraisal {
        lot: Lot,
    } = 9,
    RequestNearby {
        lot: Lot,
    } = 10,
    RequestSurvey {
        lot: Lot,
    } = 11,
    RequestSearch {
        lot: Lot,
    } = 12,
    RequestOffer {
        lot: Lot,
    } = 13,
    RelyOnAppraisal {
        row: Row,
        expect: Option<u64>,
        set_note_to_price: Option<Lot>,
    } = 14,
    RelyOnOffer {
        row: EntityRef<Offer>,
        expect: u64,
    } = 15,
}

pub type AppraisalIdentities = (
    (
        worth_query_decl::BoundedVec<Lot, 4096>,
        worth_query_decl::BoundedVec<EntityRef<Office>, 4096>,
        worth_query_decl::BoundedVec<Row, 4096>,
    ),
    (
        worth_query_decl::BoundedVec<EntityRef<Nearby>, 4096>,
        worth_query_decl::BoundedVec<EntityRef<Survey>, 4096>,
        worth_query_decl::BoundedVec<EntityRef<Search>, 4096>,
        worth_query_decl::BoundedVec<EntityRef<Offer>, 4096>,
    ),
);
#[derive(Debug, Default)]
pub struct BankOut {
    pub lots: worth_query_decl::BoundedVec<Lot, 4096>,
    pub offices: worth_query_decl::BoundedVec<EntityRef<Office>, 4096>,
    pub appraisals: worth_query_decl::BoundedVec<Row, 4096>,
    pub nearby: worth_query_decl::BoundedVec<EntityRef<Nearby>, 4096>,
    pub surveys: worth_query_decl::BoundedVec<EntityRef<Survey>, 4096>,
    pub searches: worth_query_decl::BoundedVec<EntityRef<Search>, 4096>,
    pub offers: worth_query_decl::BoundedVec<EntityRef<Offer>, 4096>,
}
impl From<AppraisalIdentities> for BankOut {
    fn from(
        ((lots, offices, appraisals), (nearby, surveys, searches, offers)): AppraisalIdentities,
    ) -> Self {
        Self {
            lots,
            offices,
            appraisals,
            nearby,
            surveys,
            searches,
            offers,
        }
    }
}

pub type Edit = EditAction;
#[worth_query_host::action(
    name = "bank.edit",
    writes(Property, Appraisal, Nearby, Survey, Office, Filing, Search, Offer)
)]
pub fn edit_action(
    d: &mut Draft<'_, Bank, Edit>,
    ops: worth_query_decl::BoundedVec<BankOp, 4096>,
) -> Result<AppraisalIdentities, Error> {
    use worth_query_ops::OpsDraftAdvancedExt;
    let mut out = BankOut::default();
    for op in ops.as_slice().iter().cloned() {
        match op {
            BankOp::InsertProperty => out.lots.try_push(d.insert(property())?)?,
            BankOp::SetNote { lot, note } => d.set(lot, Property::NOTE, note)?,
            BankOp::SetSize { lot, size } => d.set(lot, Property::SIZE, size)?,
            BankOp::SetArea { lot, x } => d.set(lot, Property::AREA, area(x.to_f64()))?,
            BankOp::InsertOffice { number } => {
                out.offices.try_push(d.insert(Office { number })?)?
            }
            BankOp::MoveOfficeScope { office, scope } => d.move_scope(
                office,
                worth_query_decl::ScopeKey::__from_raw_storage(scope),
            )?,
            BankOp::DeleteOffice { office } => d.delete(office)?,
            BankOp::InsertFilingWitnessed { office, number } => {
                d.insert_witnessed(b"filing", Filing { number }, &[office.id()])?;
            }
            BankOp::RequestAppraisal { lot } => {
                out.appraisals
                    .try_push(d.request_answer::<Appraisal>(lot)?.row())?;
            }
            BankOp::RequestNearby { lot } => {
                out.nearby
                    .try_push(d.request_answer::<Nearby>(lot)?.row())?;
            }
            BankOp::RequestSurvey { lot } => {
                out.surveys
                    .try_push(d.request_answer::<Survey>(lot)?.row())?;
            }
            BankOp::RequestSearch { lot } => {
                out.searches
                    .try_push(d.request_answer::<Search>(lot)?.row())?;
            }
            BankOp::RequestOffer { lot } => {
                out.offers.try_push(d.request_answer::<Offer>(lot)?.row())?;
            }
            BankOp::RelyOnAppraisal {
                row,
                expect,
                set_note_to_price,
            } => {
                let price = d.rely_on(row)?;
                if let Some(exp) = expect {
                    assert_eq!(price, exp);
                }
                if let Some(lot) = set_note_to_price {
                    d.set(lot, Property::NOTE, price)?;
                }
            }
            BankOp::RelyOnOffer { row, expect } => {
                assert_eq!(d.rely_on(row)?, expect);
            }
        }
    }
    Ok((
        (out.lots, out.offices, out.appraisals),
        (out.nearby, out.surveys, out.searches, out.offers),
    ))
}

#[worth_query_host::action(
    name = "bank.act_world_with",
    writes(Property, Appraisal, Nearby, Survey, Office, Filing, Search, Offer)
)]
pub fn act_world_with(
    d: &mut worth_query_host::Draft<'_, Bank, ActWorldWith>,
) -> Result<worth_query_decl::EntityRef<Property>, worth_query_host::Error> {
    d.insert(property())
}

#[worth_query_host::action(
    name = "bank.edit_on_lot",
    subject = lot,
    writes(Property, Appraisal, Nearby, Survey, Office, Filing, Search, Offer)
)]
pub fn edit_on_lot(
    d: &mut Draft<'_, Bank, EditOnLot>,
    lot: Lot,
    ops: worth_query_decl::BoundedVec<BankOp, 4096>,
) -> Result<AppraisalIdentities, Error> {
    let _ = lot;
    let mut out = BankOut::default();
    for op in ops.as_slice().iter().cloned() {
        match op {
            BankOp::SetSize { lot, size } => d.set(lot, Property::SIZE, size)?,
            BankOp::RequestAppraisal { lot } => {
                out.appraisals
                    .try_push(d.request_answer::<Appraisal>(lot)?.row())?;
            }
            BankOp::RequestNearby { lot } => {
                out.nearby
                    .try_push(d.request_answer::<Nearby>(lot)?.row())?;
            }
            BankOp::RequestSurvey { lot } => {
                out.surveys
                    .try_push(d.request_answer::<Survey>(lot)?.row())?;
            }
            BankOp::RequestSearch { lot } => {
                out.searches
                    .try_push(d.request_answer::<Search>(lot)?.row())?;
            }
            BankOp::RequestOffer { lot } => {
                out.offers.try_push(d.request_answer::<Offer>(lot)?.row())?;
            }
            BankOp::RelyOnAppraisal {
                row,
                expect,
                set_note_to_price,
            } => {
                let price = d.rely_on(row)?;
                if let Some(exp) = expect {
                    assert_eq!(price, exp);
                }
                if let Some(lot) = set_note_to_price {
                    d.set(lot, Property::NOTE, price)?;
                }
            }
            BankOp::InsertProperty
            | BankOp::SetNote { .. }
            | BankOp::SetArea { .. }
            | BankOp::InsertOffice { .. }
            | BankOp::MoveOfficeScope { .. }
            | BankOp::DeleteOffice { .. }
            | BankOp::InsertFilingWitnessed { .. }
            | BankOp::RelyOnOffer { .. } => unreachable!("unsupported op in EditOnLot"),
        }
    }
    Ok((
        (out.lots, out.offices, out.appraisals),
        (out.nearby, out.surveys, out.searches, out.offers),
    ))
}

#[worth_query_host::action(name = "bank.insert_filing_witnessed", subject = office, writes(Filing))]
pub fn insert_filing_witnessed(
    d: &mut Draft<'_, Bank, InsertFilingWitnessed>,
    office: EntityRef<Office>,
    number: u64,
) -> Result<(), Error> {
    use worth_query_ops::OpsDraftAdvancedExt;
    d.insert_witnessed(b"filing", Filing { number }, &[office.id()])?;
    Ok(())
}

worth_program! {
    pub struct Bank;
    name: "bank",



    declare: [Areas, Property, Appraisal, Nearby, Survey, Office, Filing, Search, Offer, Edit, EditOnLot, InsertFilingWitnessed, Filings, Adjoining, Price, Count, District, Filed, Estimate, Quote, Neighbor, ActWorldWith],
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
            Ok(c.probe_ids::<Areas>(window)?.is_empty().then_some(0))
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
    let lot = s.act(ActWorldWith {}).unwrap();
    (home, s, lot)
}

fn edit(s: &Session<Bank>, ops: Vec<BankOp>) -> BankOut {
    s.act(Edit {
        ops: worth_query_decl::BoundedVec::new(ops).unwrap(),
    })
    .unwrap()
    .into()
}

fn edit_lot(s: &Session<Bank>, lot: Lot, ops: Vec<BankOp>) -> BankOut {
    s.act(EditOnLot {
        lot,
        ops: worth_query_decl::BoundedVec::new(ops).unwrap(),
    })
    .unwrap()
    .into()
}

fn ask(s: &Session<Bank>, lot: Lot) -> Row {
    edit_lot(s, lot, vec![BankOp::RequestAppraisal { lot }]).appraisals[0]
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
    edit(&s, vec![BankOp::SetNote { lot, note: 1 }]);
    assert_eq!(current(&s.pin().unwrap(), row), first);
    edit(&s, vec![BankOp::SetSize { lot, size: 9 }]);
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
    let other = edit(&s, vec![BankOp::InsertProperty]).lots[0];
    let row = edit_lot(&s, lot, vec![BankOp::RequestNearby { lot }]).nearby[0];
    edit(
        &s,
        vec![BankOp::SetArea {
            lot: other,
            x: worth_query_decl::CanonicalF64::from_f64(3.).unwrap(),
        }],
    );
    assert!(
        matches!(s.pin().unwrap().standing(row).unwrap(), Some(Standing::Current { value: n, .. }) if n == 0)
    );
    edit(
        &s,
        vec![BankOp::SetArea {
            lot: other,
            x: worth_query_decl::CanonicalF64::from_f64(2.).unwrap(),
        }],
    );
    let pending = edit_lot(&s, lot, vec![BankOp::RequestNearby { lot }]).nearby[0];
    assert!(matches!(
        s.pin().unwrap().standing(pending).unwrap(),
        Some(Standing::Open)
    ));
    edit(
        &s,
        vec![BankOp::SetArea {
            lot: other,
            x: worth_query_decl::CanonicalF64::from_f64(10.).unwrap(),
        }],
    );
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
    let other = edit(&s, vec![BankOp::InsertOffice { number: 1 }]).offices[0];
    let field = ask(&s, lot);
    let all = edit_lot(&s, lot, vec![BankOp::RequestSurvey { lot }]).surveys[0];
    assert!(matches!(
        s.pin().unwrap().standing(all).unwrap(),
        Some(Standing::Current { .. })
    ));
    edit(
        &s,
        vec![BankOp::MoveOfficeScope {
            office: other,
            scope: EDITED_ELSEWHERE[0].get(),
        }],
    );
    let pin = s.pin().unwrap();
    current(&pin, field);
    assert!(matches!(
        pin.standing(all).unwrap(),
        Some(Standing::Retired { .. })
    ));
}

mod authority;
