//! Every kind of live view a consumer holds. A view is polled only once
//! woken, and what its frames built must then be what a fresh read shows.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use worth_query_ops::OpsSessionExt;

use worth_query_decl::lowering::{Declares, Query, WorthQuery};
use worth_query_host::{
    Aggregate, ChangeKind, Error, Frame, GroupDelta, LivePage, LiveStreamController, Pace, Session,
};
use worth_query_ops::Changes;

use super::super::fixture::{Held, Seen};
use super::{
    shown, visible, ByRisk, FirstOfCode, Highest, Item, Kind, Lowest, Moves, OfCode, Shown,
};

type Turn = Box<dyn FnMut(bool, &Session<Moves>) -> (String, String)>;

/// A live view and whether it was woken since its last poll.
pub struct View {
    label: &'static str,
    dirty: Arc<AtomicBool>,
    /// Polls when told to, then answers what the frames built and what a
    /// fresh read of the session shows.
    turn: Turn,
}

impl View {
    fn new(label: &'static str, dirty: Arc<AtomicBool>, turn: Turn) -> Self {
        Self { label, dirty, turn }
    }

    pub fn wake(&self) {
        self.dirty.store(true, Ordering::SeqCst);
    }

    pub fn assert_asleep(&self) {
        assert!(!self.dirty.load(Ordering::SeqCst), "{} woke", self.label);
    }

    /// Polls if woken, then holds the view to a fresh read.
    pub fn settle(&mut self, session: &Session<Moves>, context: &str) {
        let woken = self.dirty.swap(false, Ordering::SeqCst);
        let (held, fresh) = (self.turn)(woken, session);
        assert_eq!(held, fresh, "{context}: {} (woken {woken})", self.label);
    }
}

fn flag() -> (Arc<AtomicBool>, impl Fn() + Send + Sync + 'static) {
    let dirty = Arc::new(AtomicBool::new(true));
    let raised = dirty.clone();
    (dirty, move || raised.store(true, Ordering::SeqCst))
}

/// Where a view is opened: the session, or its shared audience watch.
#[derive(Clone, Copy)]
pub enum Source<'a> {
    Session(&'a Session<Moves>),
    Shared(&'a LiveStreamController<Moves>),
}

impl Source<'_> {
    fn live<Q: WorthQuery>(self, query: Q) -> LivePage<Moves, Q>
    where
        Moves: Declares<Query, Q>,
    {
        match self {
            Self::Session(session) => session.live(query, Pace::immediate()),
            Self::Shared(streams) => streams.live(query, Pace::immediate()),
        }
        .unwrap()
    }

    /// One view of every page kind, plain, folded and grouped.
    pub fn views(self, code: i64) -> Vec<View> {
        vec![
            page("of_code", Kind::OfCode(code), self.live(OfCode { code })),
            page(
                "first_of_code",
                Kind::FirstOfCode(code),
                self.live(FirstOfCode { code }),
            ),
            page("lowest", Kind::Lowest, self.live(Lowest)),
            page("highest", Kind::Highest, self.live(Highest)),
            page("by_risk", Kind::ByRisk, self.live(ByRisk)),
            folded(self.live(Lowest)),
            grouped(self.live(Lowest)),
        ]
    }
}

fn polled<Q>(held: &mut Held<Moves, Q>, woken: bool)
where
    Q: WorthQuery<From = Item>,
{
    if woken {
        held.poll();
        assert_eq!(held.poll(), Seen::Quiet, "one change is one frame");
    }
}

fn page<Q: WorthQuery<From = Item> + 'static>(
    label: &'static str,
    kind: Kind,
    live: LivePage<Moves, Q>,
) -> View {
    let (dirty, wake) = flag();
    live.on_dirty(wake).unwrap();
    let mut held = Held::new(live);
    let turn = move |woken, session: &Session<Moves>| {
        polled(&mut held, woken);
        let fresh = kind.expected(session);
        assert_eq!(fresh, kind.read(session), "a fresh read keeps the order");
        (format!("{:?}", shown(held.rows())), format!("{fresh:?}"))
    };
    View::new(label, dirty, Box::new(turn))
}

fn folded(live: LivePage<Moves, Lowest>) -> View {
    let (dirty, wake) = flag();
    let live = live.with_fold(Item::RANK);
    live.on_dirty(wake).unwrap();
    let mut held = Held::new(live);
    let turn = move |woken, session: &Session<Moves>| {
        polled(&mut held, woken);
        let fresh = fold(visible(session).iter());
        (
            format!("{:?} {:?}", held.folded(), shown(held.rows())),
            format!("{:?} {:?}", Some(fresh), Kind::Lowest.expected(session)),
        )
    };
    View::new("folded lowest", dirty, Box::new(turn))
}

fn grouped(live: LivePage<Moves, Lowest>) -> View {
    let (dirty, wake) = flag();
    let mut live = live.grouped(Item::CODE, Item::RANK);
    live.live().on_dirty(wake).unwrap();
    let mut groups: BTreeMap<i64, Aggregate> = BTreeMap::new();
    let turn = move |woken, session: &Session<Moves>| {
        if woken {
            match live.poll().unwrap() {
                Frame::Reset(all) => groups = all,
                Frame::Delta(changes) => {
                    for change in changes {
                        match change {
                            GroupDelta::Upsert { key, aggregate } => {
                                groups.insert(key, aggregate);
                            }
                            GroupDelta::Remove { key } => {
                                assert!(groups.remove(&key).is_some());
                            }
                        }
                    }
                }
                Frame::Quiet | Frame::Pending { .. } => {}
            }
        }
        let mut codes: BTreeMap<i64, Vec<Shown>> = BTreeMap::new();
        for row in visible(session) {
            codes.entry(row.code.unwrap()).or_default().push(row);
        }
        let fresh: BTreeMap<i64, Aggregate> = (codes.iter())
            .map(|(code, rows)| (*code, fold(rows.iter())))
            .collect();
        (format!("{groups:?}"), format!("{fresh:?}"))
    };
    View::new("grouped by code", dirty, Box::new(turn))
}

fn fold<'a>(rows: impl Iterator<Item = &'a Shown>) -> Aggregate {
    let ranks: Vec<i64> = rows.map(|row| row.rank.unwrap()).collect();
    Aggregate {
        count: ranks.len() as u64,
        sum: ranks.iter().sum(),
        min: ranks.iter().min().copied(),
        max: ranks.iter().max().copied(),
    }
}

/// A change stream whose consumer re-reads exactly the rows it names.
pub fn changes(session: &Session<Moves>) -> View {
    let (dirty, wake) = flag();
    let mut stream: Changes = session.changes().unwrap();
    stream.on_dirty(wake).unwrap();
    let mut held: BTreeMap<_, Shown> = (visible(session).into_iter())
        .map(|row| (row.entity, row))
        .collect();
    let turn = move |woken, session: &Session<Moves>| {
        let now: BTreeMap<_, Shown> = (visible(session).into_iter())
            .map(|row| (row.entity, row))
            .collect();
        if woken {
            match stream.poll().unwrap() {
                Frame::Reset(_) => held = now.clone(),
                Frame::Delta(changes) => {
                    assert!(changes.is_sorted_by_key(|change| change.entity));
                    for change in changes {
                        match change.kind {
                            ChangeKind::Removed => {
                                assert!(held.remove(&change.entity).is_some());
                            }
                            ChangeKind::Inserted | ChangeKind::Updated { .. } => {
                                let row = now[&change.entity].clone();
                                let told = held.insert(change.entity, row.clone());
                                assert_ne!(told, Some(row), "a change names a difference");
                            }
                        }
                    }
                }
                Frame::Quiet | Frame::Pending { .. } => {}
            }
        }
        (format!("{held:?}"), format!("{now:?}"))
    };
    View::new("changes", dirty, Box::new(turn))
}

/// The page a consumer relays without row handles, which keeps no ranked
/// index between evaluations.
pub fn relayed(streams: &Arc<LiveStreamController<Moves>>) -> Result<View, Error> {
    let (dirty, wake) = flag();
    let mut page = streams.relayed(Lowest, wake)?;
    let mut rows: Option<Vec<_>> = None;
    let turn = move |woken, session: &Session<Moves>| {
        if woken {
            let (frame, now) = page.evaluate(rows.as_deref()).unwrap();
            if let Frame::Reset(_) | Frame::Delta(_) = frame {
                rows = Some(now.into_iter().map(Arc::new).collect());
            }
        }
        let held: Vec<_> = (rows.iter().flatten()).map(|row| (**row).clone()).collect();
        let held = shown(&held);
        // Its consumer sees no handles, so rows of one rank may stand in
        // any order and any of them may fill the page: the fresh page is
        // the lowest ranks, over the rows it holds as they read now.
        let now = visible(session);
        let fresh: Vec<_> = (Kind::Lowest.expected(session).iter().enumerate())
            .map(|(at, lowest)| {
                let row = held.get(at).map_or(lowest.entity, |row| row.entity);
                let row = now.iter().find(|shown| shown.entity == row).cloned();
                (lowest.rank, row)
            })
            .collect();
        let distinct: BTreeSet<_> = held.iter().map(|row| row.entity).collect();
        assert_eq!(distinct.len(), held.len(), "a page repeats a row");
        let held: Vec<_> = held.into_iter().map(|row| (row.rank, Some(row))).collect();
        (format!("{held:?}"), format!("{fresh:?}"))
    };
    Ok(View::new("relayed lowest", dirty, Box::new(turn)))
}
