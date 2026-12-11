//! One declared query a reader keeps live, judged by Fresh-View
//! Equivalence after every step: a live page under every pace, rebuilt
//! from the frames it delivers, a live fold and a grouped fold. A page
//! that delivered a frame holds exactly the page a fresh query reads; one
//! that delivered nothing is current when it is immediate, or when the
//! reader's posture moved, which no pace holds back; a fold equals a fresh
//! fold, and the buckets a grouped fold built equal a fresh grouping.
//!
//! What a judgment saw ([`Seen`]) is all the reader observes of the query,
//! entity ids aside: what every frame told, row by row and patch by patch,
//! the query's pages walked by cursor, every surface's cost and wakes
//! ([`LiveStats`]), when its authority next moves with no commit, and the
//! folds.

use std::collections::BTreeMap;

use worth_query_decl::{Declares, FieldRef, WorthQuery};
use worth_query_host::{
    Aggregate, CausalBudget, DisclosedEntity, Error, Folded, Live, LiveStats, Pace, PinnedSnapshot,
    Session, TickSpan, Timestamp,
};

use super::grouped::{self, By, Groups};
use super::told;

/// The paces a lens holds a page under, by name.
pub const PACES: [&str; 4] = [
    "immediate",
    "debounce",
    "throttle-leading",
    "throttle-trailing",
];

fn pace(index: usize) -> Pace {
    let span = TickSpan::new(2_000_000).expect("a span");
    match index {
        0 => Pace::immediate(),
        1 => Pace::debounce(span),
        2 => Pace::throttle(span, true),
        _ => Pace::throttle(span, false),
    }
}

/// A live page, the rows its frames built, and those rows rendered as of
/// its last frame.
type Page<P, Q> = (
    Live<P, Q>,
    Vec<DisclosedEntity<<Q as WorthQuery>::From>>,
    Option<Vec<String>>,
);

/// A declared query a reader keeps live.
pub struct Lens<P, Q: WorthQuery> {
    query: fn() -> Q,
    pages: Vec<Page<P, Q>>,
    fold: Option<(Live<P, Q, Folded>, FieldRef<Q::From, i64>)>,
    groups: Option<Groups<P, Q>>,
}

/// What one judgment saw: the same in twins whose differences the reader
/// may not observe.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Seen {
    /// The rows a fresh query reads.
    pub rows: usize,
    /// Lineage and field dependencies in page order, without local ids.
    pub causal: Vec<String>,
    /// Per pace, the frame its poll delivered.
    pub frames: Vec<&'static str>,
    /// Per pace, what that frame told.
    pub told: Vec<Vec<String>>,
    /// The query's pages, walked by cursor.
    pub pages: Vec<Vec<String>>,
    /// Every live surface's [`cost`]: each page's, then the fold's.
    pub stats: Vec<LiveStats>,
    /// When the reader's authority next moves with no commit.
    pub boundary: Option<Timestamp>,
    pub fold: Option<Aggregate>,
    pub grouped: Option<grouped::Buckets>,
}

impl Seen {
    /// Whether the immediate page delivered a frame.
    pub fn immediate(&self) -> bool {
        matches!(self.frames.first(), Some(&"reset" | &"delta"))
    }
}

pub fn e(error: Error) -> String {
    format!("{} ({error})", error.spec().code)
}

/// What a live surface cost, as twins compare it. The fold's work is left
/// out: its tree is shaped by the hashes of the entity ids of the rows it
/// folds, which twins mint apart.
pub fn cost(stats: LiveStats) -> LiveStats {
    LiveStats {
        fold_work: 0,
        ..stats
    }
}

/// The rows as the reader observes them, entity ids included.
fn rendered<E>(rows: &[DisclosedEntity<E>]) -> Vec<String> {
    rows.iter().map(|row| format!("{row:?}")).collect()
}

impl<P, Q: WorthQuery> Lens<P, Q>
where
    P: Declares<Q> + Declares<Q::From>,
{
    /// `query` held live by `reader` under every pace, every wake counted,
    /// and `fold`ed when given.
    pub fn open(
        reader: &Session<P>,
        query: fn() -> Q,
        fold: Option<FieldRef<Q::From, i64>>,
    ) -> Result<Self, String> {
        let pages = (0..PACES.len())
            .map(|index| {
                let live = reader.live(query(), pace(index)).map_err(e)?;
                live.on_dirty(|| {}).map_err(e)?;
                Ok((live, Vec::new(), None))
            })
            .collect::<Result<Vec<_>, String>>()?;
        let fold = match fold {
            Some(field) => {
                let live = reader.live(query(), Pace::immediate()).map_err(e)?;
                let live = live.fold(field);
                live.on_dirty(|| {}).map_err(e)?;
                Some((live, field))
            }
            None => None,
        };
        Ok(Self {
            query,
            pages,
            fold,
            groups: None,
        })
    }

    /// Also keeps `query` folded per value of a key, as `by` names.
    pub fn grouped(mut self, reader: &Session<P>, by: By<Q>) -> Result<Self, String> {
        self.groups = Some(Groups::open(reader, (self.query)(), by)?);
        Ok(self)
    }

    /// The same observations as the page, ignoring locally minted row
    /// ids but retaining field order, multiplicity and truncation.
    fn causal(
        &self,
        pin: &PinnedSnapshot<P>,
        rows: &[DisclosedEntity<Q::From>],
    ) -> Result<Vec<String>, String> {
        let mut causal = Vec::new();
        let budget = CausalBudget {
            max_depth: 4,
            max_nodes: 16,
        };
        for row in rows {
            let id = row.id().map_err(e)?;
            let lineage = pin
                .lineage_of(id)
                .map_err(e)?
                .map(|l| (l.name, l.parents, l.successors));
            causal.push(format!("{lineage:?}"));
            if let Some((_, field)) = &self.fold {
                let why = pin.why_derived(id, *field, budget).map_err(e)?.map(|t| {
                    (
                        t.root.1,
                        t.edges
                            .into_iter()
                            .map(|(a, b)| (a.1, b.1))
                            .collect::<Vec<_>>(),
                        t.truncated,
                    )
                });
                let impact = pin.impact(id, *field, budget).map_err(e)?;
                let derived: Vec<_> = impact.derived.iter().map(|(_, field)| field).collect();
                causal.push(format!(
                    "{why:?} {derived:?} {:?} {}",
                    impact.invariants, impact.truncated
                ));
            }
        }
        Ok(causal)
    }

    /// Polls every live surface once and judges it against a fresh read by
    /// `reader`, whose posture moved since the last judgment when
    /// `posture_moved`.
    pub fn judge(&mut self, reader: &Session<P>, posture_moved: bool) -> Result<Seen, String> {
        let pin = reader.pin().map_err(e)?;
        let page = pin.query((self.query)()).map_err(e)?;
        let fresh = rendered(page.rows());
        let causal = self.causal(&pin, page.rows())?;
        let (mut frames, mut said, mut stats) = (Vec::new(), Vec::new(), Vec::new());
        for (index, (live, rows, delivered)) in self.pages.iter_mut().enumerate() {
            let pace = PACES[index];
            let (frame, told) = told::apply(live.poll().map_err(e)?, rows);
            if matches!(frame, "reset" | "delta") {
                let page = rendered(rows);
                if page != fresh {
                    return Err(format!(
                        "fresh view: the {pace} page built {page:?}, a fresh query reads {fresh:?}"
                    ));
                }
                *delivered = Some(page);
            } else if (index == 0 || posture_moved) && delivered.as_ref() != Some(&fresh) {
                return Err(format!("fresh view: the {pace} page serves a stale page"));
            }
            frames.push(frame);
            said.push(told);
            stats.push(cost(live.stats()));
        }
        let fold = match self.fold.as_mut() {
            Some((live, field)) => {
                let kept = Self::fresh_fold(reader, self.query, (live, *field))?;
                stats.push(cost(live.stats()));
                Some(kept)
            }
            None => None,
        };
        let grouped = match self.groups.as_mut() {
            Some(groups) => Some(groups.judge(reader, (self.query)())?),
            None => None,
        };
        let immediate = &self.pages[0].0;
        Ok(Seen {
            rows: fresh.len(),
            causal,
            frames,
            told: said,
            pages: told::walk(&pin, self.query)?,
            stats,
            boundary: immediate.next_posture_boundary().map_err(e)?,
            fold,
            grouped,
        })
    }

    /// The wakes each live surface delivered so far: each page's, the
    /// fold's and the grouping's.
    pub fn wakes(&self) -> Vec<u64> {
        let pages = self.pages.iter().map(|(live, ..)| live.stats());
        let fold = self.fold.iter().map(|(live, _)| live.stats());
        let groups = self.groups.iter().map(Groups::stats);
        (pages.chain(fold).chain(groups))
            .map(|stats| stats.wakes_delivered)
            .collect()
    }

    /// What `reader` reads afresh through the lens, entity ids included:
    /// the query's pages, its fold and its grouping.
    pub fn fresh(&self, reader: &Session<P>) -> Result<String, String> {
        let pin = reader.pin().map_err(e)?;
        let page = rendered(pin.query((self.query)()).map_err(e)?.rows());
        let fold = match &self.fold {
            Some((_, field)) => Some(Self::fold_of(
                &mut reader
                    .live((self.query)(), Pace::immediate())
                    .map_err(e)?
                    .fold(*field),
            )?),
            None => None,
        };
        let groups: Option<BTreeMap<i64, Aggregate>> = match &self.groups {
            Some(groups) => Some(grouped::fresh(reader, (self.query)(), groups.by())?),
            None => None,
        };
        let pages = told::walk(&pin, self.query)?;
        Ok(format!("{page:?} {pages:?} {fold:?} {groups:?}"))
    }

    /// The live fold as of a poll now, after checking it equals a fresh one.
    fn fresh_fold(
        reader: &Session<P>,
        query: fn() -> Q,
        (live, field): (&mut Live<P, Q, Folded>, FieldRef<Q::From, i64>),
    ) -> Result<Aggregate, String> {
        let kept = Self::fold_of(live)?;
        let fresh = Self::fold_of(
            &mut reader
                .live(query(), Pace::immediate())
                .map_err(e)?
                .fold(field),
        )?;
        match kept == fresh {
            true => Ok(kept),
            false => Err(format!(
                "fresh view: the live fold is {kept:?}, a fresh one {fresh:?}"
            )),
        }
    }

    /// The fold `live` holds after polling it.
    fn fold_of(live: &mut Live<P, Q, Folded>) -> Result<Aggregate, String> {
        live.poll().map_err(e)?;
        live.folded()
            .ok_or_else(|| "fresh view: a polled fold holds no value".to_owned())
    }
}

/// A hidden suffix of the adjacency list must leave both the projection
/// and the disclosure count unchanged, even across the row limit.
#[test]
fn hidden_neighbors_and_absent_neighbors_have_the_same_batch() {
    use super::super::governed_home::{
        administrator, allow, enter, open, register, Edit, Item, Linked, SetClock, OPEN, START,
    };
    use std::sync::Arc;
    use worth_query_host::{Ability, Acted, GrantTarget, RamDisk, Run, MAIN};

    #[derive(worth_query_decl::WorthProjection)]
    #[worth(of = Item)]
    struct Amount {
        amount: i64,
    }

    let observe = |hidden: i64| {
        let home = open(&RamDisk::new(), &Arc::new(SetClock::at(START)));
        let admin = administrator(&home, MAIN);
        let writer = home
            .session(admin)
            .expect("the administrator session opens");
        let reader = register(&home, "reader");
        enter(&home, reader, MAIN);
        let (visible, _) = writer
            .act::<Edit, _>(Run::Fresh, admin, None, |w| {
                let item = |amount| Item { amount, cost: 0 };
                let source = w.in_scope(OPEN).insert(item(0))?;
                let mut visible = vec![source];
                for n in 1..=hidden + 2 {
                    let target = w.in_scope(OPEN).insert(item(n))?;
                    w.relate::<Linked>(source, target)?;
                    if n <= 2 {
                        visible.push(target);
                    }
                }
                Ok(visible)
            })
            .and_then(Acted::executed)
            .expect("the source and all linked targets commit");
        for (n, id) in visible.iter().enumerate() {
            allow(
                &home,
                &format!("visible_{n}"),
                reader,
                &[Ability::Read],
                GrantTarget::Entity(id.id()),
            );
        }
        let source = visible[0];
        let all = writer
            .pin()
            .expect("the administrator pins the graph")
            .neighbors::<Linked>(source, usize::MAX)
            .expect("the administrator can read every neighbor");
        assert_eq!(
            all.steps().len(),
            usize::try_from(hidden + 2).expect("the target count fits usize")
        );
        let pin = home
            .session(reader)
            .expect("the reader session opens")
            .pin()
            .expect("the reader pins the graph");
        let batch = pin
            .neighbors_many::<Linked, Amount>(&[source], 5)
            .expect("the reader can project visible neighbors");
        assert_eq!(batch.for_source(source), batch.unique_targets());
        let values: Vec<_> = batch
            .unique_targets()
            .iter()
            .map(|&id| {
                (
                    id,
                    batch
                        .target(id)
                        .expect("every disclosed target has a projection")
                        .amount,
                )
            })
            .collect();
        (values, batch.truncated(), pin.rows_projected())
    };
    let absent = observe(0);
    assert_eq!(absent.0.len(), 2);
    assert!(!absent.1);
    assert_eq!(absent.2, 2);
    assert_eq!(observe(20), absent);
}
