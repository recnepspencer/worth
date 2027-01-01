//! Deadlines are disclosed evidence. Only explicit reliance and the
//! unconditional gate make their expiry a reason to refuse publication.
use super::fixture::datums::{inspecting, Datum, Face, Faces, Geometry, Model, NewDatum, Resolve};
use super::fixture::{
    answered, clock, config_at, entrant, principal, rights_on, OWNER, SCOPE, VIEWER,
};
use super::live_frames::{offered, vector};
use crate::suite::one_job::{on_pin, runs, taken, AskOnce, SaveOnce};
use std::sync::Arc;
use std::time::Duration;
use worth_query_decl::lowering::{BranchGateDecl, BranchPolicyDecl, Disclosed, WorthBranchPolicy};
use worth_query_decl::{
    worth_part, worth_program, Ability, BranchAuthorization, EntityRef, RebacPolicy, Timestamp,
    WorthBinaryValue, WorthBranch, WorthEntity, WorthQuery,
};
use worth_query_host::{
    Accepted, Acted, DisplayFrame, Error, Grant, GrantTarget, Home, PreparedPreview, Run, Session,
    SnapshotRead, MAIN,
};
use worth_query_open::{ManualClock, RamDisk, RamMedia};
use worth_query_ops::PinnedSnapshotOpsExt;

#[derive(WorthEntity)]
#[worth(name = "orders.quote")]
pub struct Quote {
    pub price: u64,
    #[worth(valid_until)]
    pub until: Option<Timestamp>,
}

#[derive(WorthEntity)]
#[worth(name = "orders.term")]
pub struct Term {
    #[worth(sensitive, valid_until)]
    pub until: Option<Timestamp>,
}

#[derive(WorthEntity)]
#[worth(name = "orders.waiver")]
pub struct Waiver {
    pub revision: u64,
    #[worth(index(ordered), valid_until)]
    pub until: Timestamp,
}

#[derive(WorthEntity)]
#[worth(name = "orders.note")]
pub struct Note {
    pub quantity: u64,
}

#[derive(Clone)]
pub struct OrdersClock(pub Arc<ManualClock>);

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(name = "orders.op")]
#[repr(u8)]
pub enum OrdersOp {
    RelyAndBump {
        row: EntityRef<Quote>,
        advance_micros: Option<u64>,
        panic_if_entered: bool,
    } = 1,
    RelyAndSetPrice {
        row: EntityRef<Quote>,
        price: u64,
    } = 2,
    SeedReferenceAndTerm = 3,
    DeleteFace {
        face: EntityRef<Face>,
    } = 4,
    SetFaceArea {
        face: EntityRef<Face>,
        area: u64,
    } = 5,
    RelyOnTerm {
        term: EntityRef<Term>,
    } = 6,
    SetQuotePrice {
        row: EntityRef<Quote>,
        price: u64,
    } = 7,
    SetTermUntil {
        term: EntityRef<Term>,
        until: Option<Timestamp>,
    } = 8,
    CheckOlderRelyNewerSetOlder {
        older: EntityRef<Quote>,
        expected_older_until: Timestamp,
        newer: EntityRef<Quote>,
        new_price: u64,
    } = 9,
    InsertWaiver {
        revision: u64,
        until: Timestamp,
    } = 10,
    CheckFirstWaiverRelySecondInsertQuote {
        first: EntityRef<Waiver>,
        expected_first_until: Timestamp,
        second: EntityRef<Waiver>,
    } = 11,
}

#[derive(Clone, Debug, Default)]
pub struct OrdersOut {
    pub faces: Vec<EntityRef<Face>>,
    pub datums: Vec<EntityRef<Datum>>,
    pub waivers: Vec<EntityRef<Waiver>>,
    pub quotes: Vec<EntityRef<Quote>>,
}

#[worth_query_host::action(
    name = "orders.edit",
    writes(Quote, Term, Waiver, Note, Model, Face, Datum),
    with = OrdersClock
)]
pub fn edit(
    d: &mut worth_query_host::Draft<'_, Orders, Edit>,
    clock: &OrdersClock,
    ops: worth_query_decl::BoundedVec<OrdersOp, 4096>,
) -> Result<OrdersOut, Error> {
    use worth_query_ops::OpsDraftAdvancedExt;
    let mut out = OrdersOut::default();
    for op in ops.as_slice().iter().cloned() {
        match op {
            OrdersOp::RelyAndBump {
                row,
                advance_micros,
                panic_if_entered,
            } => {
                // A part's reliance must still fence writes through the outer draft.
                d.part::<Quotes>().rely_on_valid(row)?;
                if panic_if_entered {
                    panic!("expired draft");
                }
                if let Some(us) = advance_micros {
                    clock.0.advance(Duration::from_micros(us)).unwrap();
                }
                let price = d.get_row(row)?.unwrap().price;
                d.set(row, Quote::PRICE, price + 1)?;
            }
            OrdersOp::RelyAndSetPrice { row, price } => {
                d.rely_on_valid(row)?;
                d.set(row, Quote::PRICE, price)?;
            }
            OrdersOp::SeedReferenceAndTerm => {
                let model = d.insert(Model { revision: 0 })?;
                let face = d.insert(Face { model, area: 1 })?;
                d.name_entity(face, "pick.faces", b"original")?;
                let target = d.named::<Faces>(face)?;
                let datum = d.insert(NewDatum { model, target }.build()?)?;
                d.insert(Term { until: Some(at(1)) })?;
                out.faces.push(face);
                out.datums.push(datum);
            }
            OrdersOp::DeleteFace { face } => d.delete(face)?,
            OrdersOp::SetFaceArea { face, area } => d.set(face, Face::AREA, area)?,
            OrdersOp::RelyOnTerm { term } => d.rely_on_valid(term)?,
            OrdersOp::SetQuotePrice { row, price } => d.set(row, Quote::PRICE, price)?,
            OrdersOp::SetTermUntil { term, until } => d.set(term, Term::UNTIL, until)?,
            OrdersOp::CheckOlderRelyNewerSetOlder {
                older,
                expected_older_until,
                newer,
                new_price,
            } => {
                assert_eq!(d.get_row(older)?.unwrap().until, Some(expected_older_until));
                d.rely_on_valid(newer)?;
                d.set(older, Quote::PRICE, new_price)?;
            }
            OrdersOp::InsertWaiver { revision, until } => {
                out.waivers.push(d.insert(Waiver { revision, until })?);
            }
            OrdersOp::CheckFirstWaiverRelySecondInsertQuote {
                first,
                expected_first_until,
                second,
            } => {
                assert_eq!(d.get_row(first)?.unwrap().until, expected_first_until);
                d.rely_on_valid(second)?;
                out.quotes.push(d.insert(Quote {
                    price: 1,
                    until: None,
                })?);
            }
        }
    }
    Ok(out)
}

#[derive(WorthQuery)]
#[worth(name = "orders.cheapest", from = Quote, public, order_by(price), select(price), limit = 1)]
pub struct Cheapest {}

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "orders.price", question = EntityRef<Quote>, output = u64, memo(Quote::PRICE), reads(Quote::PRICE))]
pub struct Price;

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "orders.quantity", question = EntityRef<Note>, output = u64, reads(Note::QUANTITY), memo = none)]
pub struct Quantity;

/// What to add up, asking for each of them.
#[derive(WorthBinaryValue, worth_query_decl::WorthQuestion)]
#[worth(name = "orders.totalling")]
#[repr(u8)]
pub enum Totalling {
    Prices(Vec<Row>) = 1,
    /// One quantity this many times over.
    Repeated(EntityRef<Note>, u64) = 2,
}

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "orders.total", question = Totalling, output = u64, reads(Note::QUANTITY), uses(Price, Quantity))]
pub struct Total;

const REFERENCES: BranchGateDecl = BranchGateDecl::reference::<Resolve>();
const CURRENT: BranchGateDecl = BranchGateDecl::current::<Term>();
pub struct Terms;
impl ::worth_query_decl::__macro::WorthDeclaration for Terms {
    type Kind = ::worth_query_decl::lowering::Policy;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Policy(
            <Self as ::worth_query_decl::lowering::WorthBranchPolicy>::POLICY,
        );
}
impl WorthBranchPolicy for Terms {
    const POLICY: BranchPolicyDecl =
        BranchPolicyDecl::new("orders.policy", &[REFERENCES, CURRENT], &[]);
}

#[derive(WorthBranch)]
#[worth(name = "main", policy = Terms)]
pub struct Main;

worth_part! {
    pub struct Quotes;
    declare: [Quote],
}

#[worth_query_host::action(name = "orders.insert_quote", writes(Quote))]
pub fn insert_quote(
    d: &mut worth_query_host::Draft<'_, Orders, InsertQuote>,
    scope: Option<u64>,
    price: u64,
    until: Option<Timestamp>,
) -> Result<worth_query_decl::EntityRef<Quote>, worth_query_host::Error> {
    match scope {
        Some(s) => d
            .in_scope(worth_query_decl::ScopeKey::__from_raw_storage(s))
            .insert(Quote { price, until }),
        None => d.insert(Quote { price, until }),
    }
}

#[worth_query_host::action(name = "orders.insert_note", writes(Note))]
pub fn insert_note(
    d: &mut worth_query_host::Draft<'_, Orders, InsertNote>,
    scope: Option<u64>,
    quantity: u64,
) -> Result<worth_query_decl::EntityRef<Note>, worth_query_host::Error> {
    match scope {
        Some(s) => d
            .in_scope(worth_query_decl::ScopeKey::__from_raw_storage(s))
            .insert(Note { quantity }),
        None => d.insert(Note { quantity }),
    }
}

#[worth_query_host::action(name = "orders.insert_term", writes(Term))]
pub fn insert_term(
    d: &mut worth_query_host::Draft<'_, Orders, InsertTerm>,
    scope: Option<u64>,
    until: Option<Timestamp>,
) -> Result<worth_query_decl::EntityRef<Term>, worth_query_host::Error> {
    match scope {
        Some(s) => d
            .in_scope(worth_query_decl::ScopeKey::__from_raw_storage(s))
            .insert(Term { until }),
        None => d.insert(Term { until }),
    }
}

#[worth_query_host::action(name = "orders.set_note_quantity", writes(Note::QUANTITY))]
pub fn set_note_quantity(
    d: &mut worth_query_host::Draft<'_, Orders, SetNoteQuantity>,
    row: worth_query_decl::EntityRef<Note>,
    value: u64,
) -> Result<(), worth_query_host::Error> {
    d.set(row, Note::QUANTITY, value)
}

#[worth_query_host::action(name = "orders.set_quote_until", writes(Quote::UNTIL))]
pub fn set_quote_until(
    d: &mut worth_query_host::Draft<'_, Orders, SetQuoteUntil>,
    row: worth_query_decl::EntityRef<Quote>,
    value: Option<Timestamp>,
) -> Result<(), worth_query_host::Error> {
    d.set(row, Quote::UNTIL, value)
}

worth_program! {
    pub struct Orders;
    name: "orders", parts: [Quotes, Geometry],
    resources: [OrdersClock],

    declare: [Terms, Main, Term, Waiver, Note, Edit, Cheapest, Price, Quantity, Total, InsertQuote, InsertNote, InsertTerm, SetNoteQuantity, SetQuoteUntil],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

type Row = EntityRef<Quote>;
fn at(offset: i64) -> Timestamp {
    Timestamp::from_unix_micros(1_000_000 + offset)
}

fn open(disk: &RamDisk, time: Arc<ManualClock>) -> Home<Orders> {
    inspecting(worth_query_open::HomeBuilder::new(
        RamMedia::new(disk),
        config_at(time.clone()),
    ))
    .provide(OrdersClock(time))
    .bind_recipe::<Price>(|c, row| Ok(c.field(*row, Quote::PRICE)?.present().unwrap()))
    .bind_recipe::<Quantity>(|c, note| Ok(c.row(*note)?.quantity))
    .bind_recipe::<Total>(|c, asked| {
        let answers = match asked {
            Totalling::Prices(rows) => c.ask_each::<Price>(rows)?,
            Totalling::Repeated(note, times) => {
                c.ask_each::<Quantity>(&vec![*note; *times as usize])?
            }
        };
        Ok(answers.into_iter().map(answered).sum())
    })
    .open()
    .unwrap()
    .0
}

fn world() -> (Arc<ManualClock>, Home<Orders>, Session<Orders>) {
    let time = clock();
    let home = open(&RamDisk::new(), time.clone());
    let owner = home.session(principal(&home, "owner", OWNER)).unwrap();
    (time, home, owner)
}

fn quote(s: &Session<Orders>, price: u64, until: Option<Timestamp>) -> Row {
    s.act(Run::fresh(InsertQuote {
        scope: None,
        price,
        until,
    }))
    .and_then(Acted::executed)
    .unwrap()
    .0
}

fn rely_with(
    s: &Session<Orders>,
    row: Row,
    advance_micros: Option<u64>,
    panic_if_entered: bool,
) -> Result<(), Error> {
    s.act(Run::fresh(Edit {
        ops: worth_query_decl::BoundedVec::new(vec![OrdersOp::RelyAndBump {
            row,
            advance_micros,
            panic_if_entered,
        }])
        .unwrap(),
    }))
    .and_then(Acted::executed)
    .map(drop)
}

fn rely(s: &Session<Orders>, row: Row) -> Result<(), Error> {
    rely_with(s, row, None, false)
}

#[test]
fn disclosed_meet_wakes_once_then_withdraws_at_the_grant_boundary() {
    let (time, home, s) = world();
    let early = quote(&s, 1, Some(at(2)));
    let later = quote(&s, 2, Some(at(4)));
    let reader = entrant(&home, "reader");
    let target = GrantTarget::Scope(SCOPE);
    let grant = Grant::allow(
        worth_query_host::grant_named(b"window"),
        reader,
        rights_on(target, VIEWER),
        target,
    );
    home.govern(|tx| tx.grant(&grant.expiring_at(at(5))))
        .unwrap();
    let mut display = home.session(reader).unwrap().frames().unwrap();
    let first = offered(&mut display);
    let token = *first.shown().head();
    let prior = first.shown().as_of();
    let pin = first.shown().pin().clone();
    assert_eq!(pin.row(later).unwrap().price, 2);
    assert_eq!(pin.row(early).unwrap().price, 1);
    assert_eq!(display.accept(first).unwrap(), Accepted::Shown);
    assert_eq!(display.next_wake().unwrap(), Some(at(2)));
    assert!(matches!(display.poll().unwrap(), DisplayFrame::Quiet));
    time.advance(Duration::from_micros(2)).unwrap();
    let next = offered(&mut display);
    assert_eq!(*next.shown().head(), token);
    assert_ne!(next.shown().as_of(), prior);
    assert_eq!(next.shown().as_of(), at(2));
    assert_eq!(next.shown().pin().row(early).unwrap().price, 1);
    assert_eq!(display.accept(next).unwrap(), Accepted::Shown);
    assert_eq!(display.next_wake().unwrap(), Some(at(5)));
    assert!(matches!(display.poll().unwrap(), DisplayFrame::Quiet));
    time.advance(Duration::from_micros(3)).unwrap();
    assert!(matches!(display.poll().unwrap(), DisplayFrame::Withdrawn));
    assert!(display.shown().is_none());
    assert!(offered(&mut display)
        .shown()
        .pin()
        .get_row(early)
        .unwrap()
        .is_none());
}

#[test]
fn page_binds_only_the_selected_row_even_when_the_deadline_is_unprojected() {
    let (time, _home, s) = world();
    let loser = quote(&s, 10, Some(at(1)));
    let winner = quote(&s, 9, Some(at(3)));
    let mut display = s.frames().unwrap();
    let abandoned = offered(&mut display);
    assert_eq!(abandoned.shown().pin().row(loser).unwrap().price, 10);
    drop(abandoned);
    let offer = offered(&mut display);
    let page = offer.shown().pin().query(Cheapest {}).unwrap();
    assert_eq!(page.rows().len(), 1);
    assert_eq!(page.rows()[0].id().unwrap(), winner);
    assert_eq!(display.accept(offer).unwrap(), Accepted::Shown);
    assert_eq!(display.next_wake().unwrap(), Some(at(3)));
    time.advance(Duration::from_micros(1)).unwrap();
    assert!(matches!(display.poll().unwrap(), DisplayFrame::Quiet));
    time.advance(Duration::from_micros(2)).unwrap();
    let update = offered(&mut display);
    assert_eq!(
        update
            .shown()
            .pin()
            .query(Cheapest {})
            .unwrap()
            .rows()
            .len(),
        1
    );
    assert_eq!(display.accept(update).unwrap(), Accepted::Shown);
    assert!(matches!(display.poll().unwrap(), DisplayFrame::Quiet));
}

fn create_note(s: &Session<Orders>) -> EntityRef<Note> {
    s.act(Run::fresh(InsertNote {
        scope: None,
        quantity: 3,
    }))
    .and_then(Acted::executed)
    .unwrap()
    .0
}

fn hidden_transcript(end: i64) -> Vec<u64> {
    let (time, home, s) = world();
    let quote = quote(&s, 1, Some(at(end)));
    let term = s
        .act(Run::fresh(InsertTerm {
            scope: None,
            until: Some(at(end)),
        }))
        .and_then(Acted::executed)
        .unwrap()
        .0;
    let mut transcript = Vec::new();
    let supplier = entrant(&home, "supplier");
    let limited = principal(&home, "limited", VIEWER);
    let mut displays = [supplier, limited].map(|who| home.session(who).unwrap().frames().unwrap());
    for d in &mut displays {
        let offer = offered(d);
        let pin = offer.shown().pin();
        if pin.principal() == limited {
            assert!(pin.exists(term).unwrap());
            assert!(matches!(pin.view(term).unwrap().until, Disclosed::Withheld));
        } else {
            assert!(pin.get_row(quote).unwrap().is_none());
        }
        transcript.push(pin.rows_projected());
        assert_eq!(d.accept(offer).unwrap(), Accepted::Shown);
        assert_eq!(d.next_wake().unwrap(), None);
    }
    let mut owner = s.frames().unwrap();
    let offer = offered(&mut owner);
    assert!(offer.shown().pin().exists(term).unwrap());
    assert_eq!(owner.accept(offer).unwrap(), Accepted::Shown);
    assert_eq!(owner.next_wake().unwrap(), Some(at(end)));
    for _ in 0..5 {
        time.advance(Duration::from_micros(1)).unwrap();
        for d in &mut displays {
            assert!(matches!(d.poll().unwrap(), DisplayFrame::Quiet));
            transcript.push(d.next_wake().unwrap().map_or(0, |_| 1));
        }
    }
    transcript
}

fn rollback() -> bool {
    let disk = RamDisk::new();
    let time = clock();
    let home = open(&disk, time.clone());
    let who = principal(&home, "owner", OWNER);
    let s = home.session(who).unwrap();
    let row = quote(&s, 1, Some(at(2)));
    let old = quote(&s, 2, Some(at(1)));
    let note = create_note(&s);
    let target = GrantTarget::Scope(SCOPE);
    let branch = GrantTarget::Branch(MAIN);
    let temporary = entrant(&home, "temporary steward");
    let permanent = entrant(&home, "permanent steward");
    for (who, label) in [(temporary, "temporary"), (permanent, "permanent")] {
        let grant = Grant::allow(
            worth_query_host::grant_named(label.as_bytes()),
            who,
            rights_on(branch, &[Ability::Protect]),
            branch,
        );
        let grant = if who == temporary {
            grant.expiring_at(at(5))
        } else {
            grant
        };
        home.govern(|tx| tx.grant(&grant)).unwrap();
    }
    let grant = worth_query_host::grant_named(b"revocable");
    let reader = entrant(&home, "reader");
    home.govern(|tx| {
        tx.grant(&Grant::allow(
            grant,
            reader,
            rights_on(target, VIEWER),
            target,
        ))
    })
    .unwrap();
    time.advance(Duration::from_micros(1)).unwrap();
    rely(&s, row).unwrap();
    let head = s.branch_head().unwrap();
    drop((s, home));
    disk.crash();
    let wall = clock();
    let home = open(&disk, wall.clone());
    assert_eq!(home.clock().unwrap(), at(1));
    let s = home.session(who).unwrap();
    assert_eq!(s.pin().unwrap().row(row).unwrap().until, Some(at(2)));
    let refused = s.act(Run::fresh(Edit {
        ops: worth_query_decl::BoundedVec::new(vec![OrdersOp::RelyAndSetPrice { row, price: 7 }])
            .unwrap(),
    }));
    assert!(
        matches!(&refused, Err(__e) if __e.code() == "REL_TIME_UNAVAILABLE"),
        "{refused:?}"
    );
    assert_eq!(s.branch_head().unwrap().head(), head.head());
    s.act(Run::fresh(SetNoteQuantity {
        row: note,
        value: 4,
    }))
    .and_then(Acted::executed)
    .unwrap();
    assert_eq!(s.pin().unwrap().row(note).unwrap().quantity, 4);
    assert_eq!(s.pin().unwrap().row(old).unwrap().until, Some(at(1)));
    s.act(Run::fresh(SetQuoteUntil {
        row: old,
        value: Some(at(6)),
    }))
    .and_then(Acted::executed)
    .unwrap();
    assert_eq!(s.pin().unwrap().row(old).unwrap().until, Some(at(6)));
    assert!(worth_query_ops::OpsHome::new(&home)
        .governance()
        .grant_stands(target, grant, None)
        .unwrap());
    home.govern(|tx| tx.revoke(target, grant)).unwrap();
    assert!(!worth_query_ops::OpsHome::new(&home)
        .governance()
        .grant_stands(target, grant, None)
        .unwrap());
    let gated = s.act(Run::fresh(InsertTerm {
        scope: None,
        until: Some(at(5)),
    }));
    assert!(
        matches!(&gated, Err(__e) if __e.code() == "REL_TIME_UNAVAILABLE"),
        "{gated:?}"
    );
    // The covered floor is still inside the grant window. Clamping the
    // authority sample alone would let a temporary steward change policy.
    let temporary = home.session(temporary).unwrap();
    let permanent = home.session(permanent).unwrap();
    let original = worth_query_ops::OpsHome::new(&home)
        .governance()
        .protection(MAIN)
        .unwrap();
    let locked = original.forbid_direct_writes();
    assert_ne!(original, locked);
    let change = temporary.branches().protect(MAIN, locked);
    assert!(
        matches!(&change, Err(__e) if __e.code() == "REL_TIME_UNAVAILABLE"),
        "{change:?}"
    );
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .governance()
            .protection(MAIN)
            .unwrap(),
        original
    );
    permanent.branches().protect(MAIN, locked).unwrap();
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .governance()
            .protection(MAIN)
            .unwrap(),
        locked
    );
    wall.advance(Duration::from_micros(1)).unwrap();
    temporary.branches().protect(MAIN, original).unwrap();
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .governance()
            .protection(MAIN)
            .unwrap(),
        original
    );
    rely(&s, row).unwrap();
    refused.is_ok()
}

mod deadlines;
mod selection;

#[test]
fn recorded_watch_resamples_at_equality_and_tracks_a_changed_deadline() {
    use worth_query_host::Live;
    let (time, _home, s) = world();
    let row = quote(&s, 1, Some(at(4)));
    let mut watch = s
        .watch(
            move |r, now| Ok(r.row(row)?.until.is_some_and(|until| now >= until)),
            || {},
        )
        .unwrap();
    assert_eq!(watch.poll().unwrap(), Live::Value(false));
    assert_eq!(watch.next_wake().unwrap(), Some(at(4)));
    time.advance(Duration::from_micros(3)).unwrap();
    assert_eq!(watch.poll().unwrap(), Live::Pending(Some(at(4))));
    time.advance(Duration::from_micros(1)).unwrap();
    assert_eq!(watch.poll().unwrap(), Live::Value(true));
    assert_eq!(watch.poll().unwrap(), Live::Pending(None));
    s.act(Run::fresh(SetQuoteUntil {
        row,
        value: Some(at(6)),
    }))
    .unwrap();
    assert_eq!(watch.poll().unwrap(), Live::Value(false));
    assert_eq!(watch.next_wake().unwrap(), Some(at(6)));
    time.advance(Duration::from_micros(2)).unwrap();
    assert_eq!(watch.poll().unwrap(), Live::Value(true));
}
