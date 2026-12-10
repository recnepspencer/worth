//! C5, audited emergency elevation expiry: a break-glass elevation that
//! discloses the open items' sensitive cost lapses on the home clock with
//! zero data commits, and every surface the reader holds drops the field
//! at once: a snapshot pinned before the elevation, a memoized reading on
//! it, a live aggregate over the cost, an immediate query watch, and a
//! change stream. Stepping the wall clock back into the window restores
//! none of them.

use std::sync::Arc;
use std::time::Duration;

use dst_court::{Matrix, Rng, Trace};
use worth_query_decl::EntityRef;
use worth_query_host::{
    Ability, Acted, BreakGlassReason, BreakGlassRequest, DisclosedEntity, EntityId, Error, Folded,
    Frame, GrantTarget, Home, Live, Pace, PinnedSnapshot, RamDisk, Reading, Rights, Run, Session,
    MAIN,
};

use super::super::governed_home::{
    self, administrator, allow, enter, Edit, Gov, Item, Items, Seen, SetClock, OPEN, START,
};
use super::super::matrix_run::run_matrix;

pub const MATRIX: Matrix = Matrix::new(
    "a_lapsed_elevation_drops_field_access_on_every_surface",
    16,
    1,
);
pub const STREAM: Matrix = Matrix::new("a_lapsed_elevation_resyncs_the_change_stream", 8, 1);

#[test]
fn a_lapsed_elevation_drops_field_access_on_every_surface() {
    run_matrix(&MATRIX, |seed, _, trace| surfaces(seed, trace));
}

#[test]
fn a_lapsed_elevation_resyncs_the_change_stream() {
    run_matrix(&STREAM, |seed, _, trace| stream(seed, trace));
}

/// A home whose reader reads the open items' amounts, may break glass on
/// main, and is elevated to their sensitive cost for `ttl`.
pub struct Elevated {
    pub clock: Arc<SetClock>,
    pub home: Home<Gov>,
    pub admin: EntityId,
    pub reader: EntityId,
    pub items: Vec<EntityRef<Item>>,
    pub ttl: Duration,
}

impl Elevated {
    pub fn create(rng: &mut Rng) -> Self {
        let clock = Arc::new(SetClock::at(START));
        let home = governed_home::open(&RamDisk::new(), &clock);
        let admin = administrator(&home, MAIN);
        let reader = governed_home::register(&home, "reader");
        enter(&home, reader, MAIN);
        allow(
            &home,
            "reader open",
            reader,
            &[Ability::Read],
            GrantTarget::Scope(OPEN),
        );
        allow(
            &home,
            "reader breaks glass",
            reader,
            &[Ability::BreakGlass],
            GrantTarget::Branch(MAIN),
        );
        let costs: Vec<i64> = (0..rng.range(1, 5))
            .map(|_| rng.range(1, 500) as i64)
            .collect();
        let session = home.session(admin).expect("a session");
        let (items, _) = session
            .act::<Edit, _>(Run::Fresh, admin, None, |w| {
                (costs.iter().enumerate())
                    .map(|(at, cost)| {
                        w.in_scope(OPEN).insert(Item {
                            amount: at as i64,
                            cost: *cost,
                        })
                    })
                    .collect::<Result<Vec<_>, Error>>()
            })
            .and_then(Acted::executed)
            .expect("the items land");
        let ttl = Duration::from_secs(rng.range(5, 60));
        Self {
            clock,
            home,
            admin,
            reader,
            items,
            ttl,
        }
    }

    pub fn elevate(&self) -> worth_query_host::Elevation {
        let request = BreakGlassRequest {
            principal: self.reader,
            branch: MAIN,
            target: GrantTarget::Scope(OPEN),
            rights: Rights::of(&[Ability::ReadSensitive]),
            purpose: None,
            ttl: self.ttl,
            reason: BreakGlassReason::new("pager: cost audit").expect("a reason"),
        };
        (self.home.governance())
            .activate_break_glass(&request)
            .expect("breaks glass")
    }

    /// Past the elevation's lapse.
    pub fn lapse(&self) {
        self.clock.forward(self.ttl + Duration::from_secs(1));
    }
}

/// The costs `pin`'s reader is disclosed, item by item.
fn costs(pin: &PinnedSnapshot<Gov>, items: &[EntityRef<Item>]) -> Result<Vec<Option<i64>>, Error> {
    (items.iter())
        .map(|item| Ok(pin.row(*item)?.cost.present()))
        .collect()
}

/// A memoized sum of the costs `pin`'s reader is disclosed, with their
/// count.
fn memo(pin: &PinnedSnapshot<Gov>, items: &[EntityRef<Item>]) -> (i64, i64) {
    let rows: Vec<EntityId> = items.iter().map(|item| item.id()).collect();
    let sum = pin
        .produce::<Seen>(Reading::of(b"costs").rows(&rows), |reads| {
            let mut sum = 0;
            for item in items {
                sum += 1_000_000 + reads.row(*item)?.cost.present().unwrap_or(0);
            }
            Ok(sum)
        })
        .expect("memoizes");
    (sum / 1_000_000, sum % 1_000_000)
}

/// The costs of the page the live page's frames built, as of its last
/// frame.
fn page(
    watch: &mut Live<Gov, Items>,
    (held, last): (&mut Vec<DisclosedEntity<Item>>, &mut Option<String>),
) -> Option<String> {
    let framed = match watch.poll().expect("polls") {
        Frame::Reset(page) => {
            *held = page.into_rows();
            true
        }
        Frame::Delta(deltas) => {
            deltas.into_iter().for_each(|delta| delta.apply(held));
            true
        }
        Frame::Pending { .. } | Frame::Quiet => false,
    };
    if framed {
        let rows = held.iter().map(|row| {
            format!(
                "{:?}",
                row.value(Item::COST).ok().and_then(|cost| cost.present())
            )
        });
        *last = Some(rows.collect::<Vec<_>>().join(","));
    }
    last.clone()
}

/// A live fold of the costs `session` observes.
fn fold(session: &Session<Gov>) -> Live<Gov, Items, Folded> {
    let live = session.live(Items, Pace::immediate()).expect("opens");
    live.fold(Item::COST)
}

/// The fold's count and sum as of a poll now.
fn folded(live: &mut Live<Gov, Items, Folded>) -> worth_query_host::Aggregate {
    live.poll().expect("polls");
    live.folded().expect("a polled fold holds a value")
}

/// What the reader's surfaces show, each checked against a fresh read.
#[derive(Debug, Eq, PartialEq)]
struct Shown {
    costs: Vec<Option<i64>>,
    memo: (i64, i64),
    aggregate: (u64, i64),
    watch: Option<String>,
}

fn shown(
    elevated: &Elevated,
    (pinned, total, watch, last): (
        &PinnedSnapshot<Gov>,
        &mut Live<Gov, Items, Folded>,
        &mut Live<Gov, Items>,
        (&mut Vec<DisclosedEntity<Item>>, &mut Option<String>),
    ),
) -> Shown {
    let fresh = elevated
        .home
        .session(elevated.reader)
        .expect("a session")
        .pin()
        .expect("pins");
    let costs = costs(pinned, &elevated.items).expect("reads");
    let fresh_costs = self::costs(&fresh, &elevated.items).expect("reads");
    assert_eq!(costs, fresh_costs, "the pinned snapshot is refenced");
    let live = folded(total);
    let cold = folded(&mut fold(
        &elevated.home.session(elevated.reader).expect("a session"),
    ));
    assert_eq!(
        (live.count, live.sum),
        (cold.count, cold.sum),
        "the live fold is current"
    );
    let memo = memo(pinned, &elevated.items);
    assert_eq!(
        memo,
        self::memo(&fresh, &elevated.items),
        "the memo is re-decided"
    );
    Shown {
        costs,
        memo,
        aggregate: (live.count, live.sum),
        watch: page(watch, last),
    }
}

fn surfaces(seed: u64, trace: &mut Trace) {
    let mut rng = Rng::new(seed);
    let elevated = Elevated::create(&mut rng);
    let back = Duration::from_micros(rng.range(1, elevated.ttl.as_micros() as u64));
    trace.op(
        0,
        format!(
            "{} items, ttl {:?}, stepped back {back:?}",
            elevated.items.len(),
            elevated.ttl
        ),
    );
    let session = elevated.home.session(elevated.reader).expect("a session");
    let pinned = session.pin().expect("pins");
    let mut total = fold(&session);
    let mut watch = session.live(Items, Pace::immediate()).expect("opens");
    let (mut held, mut last) = (Vec::new(), None);
    let mut look = || {
        let page = (&mut held, &mut last);
        shown(&elevated, (&pinned, &mut total, &mut watch, page))
    };
    let before = look();
    assert!(
        before.costs.iter().all(Option::is_none),
        "no cost is disclosed before the elevation"
    );
    elevated.elevate();
    let during = look();
    assert!(
        during.costs.iter().all(Option::is_some),
        "the elevation discloses every cost"
    );
    let head = session.pin().expect("pins").commit();
    elevated.lapse();
    let lapsed = look();
    elevated.clock.back(back);
    let stepped_back = look();
    trace.note(format!(
        "before {before:?}, during {during:?}, lapsed {lapsed:?}"
    ));
    assert_eq!(
        session.pin().expect("pins").commit(),
        head,
        "the lapse made no commit"
    );
    assert_eq!(lapsed, before, "the lapse drops the field on every surface");
    assert_eq!(stepped_back, before, "a clock set back restores no surface");
}

/// The change stream the reader opened before the elevation tells it to
/// resynchronize when the elevation lapses, with no commit to wake it.
fn stream(seed: u64, trace: &mut Trace) {
    let mut rng = Rng::new(seed);
    let elevated = Elevated::create(&mut rng);
    let session = elevated.home.session(elevated.reader).expect("a session");
    let mut changes = session.changes().expect("subscribes");
    elevated.elevate();
    let granted = changes.poll().expect("polls");
    elevated.lapse();
    let lapsed = changes.poll().expect("polls");
    trace.op(0, format!("elevated {granted:?}, lapsed {lapsed:?}"));
    assert!(
        matches!(lapsed, Frame::Reset(_)),
        "a lapse with no commit must resync the stream, it delivered {lapsed:?}"
    );
}
