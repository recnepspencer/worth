//! The rows a live query admits, kept current incrementally ([`Rows`]):
//! in its order for a page, or only which they are for a fold. An
//! evaluation reads only the rows the
//! branch changed since the last one, as the principal's view discloses
//! them, and moves each one's position, `O(k log N)` for `k` rows, on its
//! branch or across an undo, a redo or a move of its session to another
//! branch; a batch denser than [`DensityAdaptive`] allows, a change of the
//! principal's authority, or other authority deciding the branch it is on
//! now rebuilds every row instead, `O(N)`, so a revoked row or field
//! leaves at once. Density counts the distinct rows of the query's entity
//! whose read fields changed, never another table's rows or an unread
//! field. The fold, when there is one, moves with the same rows, and reads
//! its fields of them even when the query does not show them.

use std::sync::Arc;

use worth_authz::RowOrder;
use worth_exec::{issue_root_work, CancellationSource, ChargedBytes, DensityAdaptive, Work};
use worth_id::{usize_to_u64, EntityId};
use worth_query_decl::{QueryDecl, QueryParam};
use worth_relational::{ReadView, WatchFootprint};

use super::cursor::Moved;
use super::fold::FoldTree;
use super::ranked::Rows;
use super::reduce::Aggregate;
use crate::disclose::{Pinned, Slots};
use crate::home::{discloses_alike, DisclosureFingerprint, Mark};
use crate::query::{self, Matcher, Paging, QueryPage, QueryPlan, Serves};
use crate::session::{Point, SharedPage, Transition};
use crate::{Error, Unknown};

/// What the last evaluation did to the admitted rows.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Touched {
    /// Rows it re-read: the changed ones, or every one when it rebuilt.
    pub(super) rows: u64,
    pub(super) rebuilt: bool,
    /// Buckets of a grouped fold it changed.
    pub(super) buckets: u64,
}

/// One evaluation's reading of the branch: the query's admission
/// and order.
struct Reading<'r> {
    matcher: &'r Matcher<'r>,
    order: Arc<RowOrder>,
    work: Work,
}

/// Every row a live query admits, and the fold over them.
pub(super) struct Admitted {
    shared: Option<Arc<SharedPage>>,
    /// The posture the principal moved to since evaluation through nothing it
    /// observes, while no move it observes came between.
    adopted: Option<DisclosureFingerprint>,
    rows: Rows,
    point: Option<Arc<Point>>,
    plan: QueryPlan,
    fold: Option<Box<FoldTree>>,
    pub(super) touched: Touched,
}

impl Admitted {
    /// No rows yet: kept in order for a page when `ranked`, and folded
    /// by `fold`.
    pub(super) fn new(ranked: bool, fold: Option<FoldTree>) -> Self {
        Self {
            shared: None,
            adopted: None,
            rows: Rows::new(ranked),
            point: None,
            plan: QueryPlan::Scan,
            fold: fold.map(Box::new),
            touched: Touched::default(),
        }
    }

    pub(super) fn page_rows(shared: Arc<SharedPage>) -> Self {
        Self {
            shared: Some(shared),
            ..Self::new(true, None)
        }
    }

    pub(super) fn release(&mut self) {
        self.shared = None;
    }

    /// The fields the fold reads, if any.
    pub(super) fn folding(&self) -> Vec<usize> {
        self.fold
            .as_deref()
            .map(FoldTree::fields)
            .unwrap_or_default()
    }

    /// What an evaluation serves of the rows, also reading `folding`: the
    /// query's page when the rows are kept in order, else only groups.
    pub(super) fn serves<'f>(&self, folding: &'f [usize]) -> Serves<'f> {
        match self.rows.ranked() {
            true => Serves::Page(folding),
            false => Serves::Groups(folding),
        }
    }

    pub(super) fn folded(&self) -> Option<Aggregate> {
        self.fold.as_deref().map(FoldTree::answer)
    }

    pub(super) fn fold(&self) -> Option<&FoldTree> {
        self.fold.as_deref()
    }

    /// Notes what `moved` since the last poll: a move of the posture the
    /// principal observes forgets any adoption, and one through nothing it
    /// observes is taken as the posture the rows stand under, if the next
    /// update reads under it. Rows decided under the posture before it
    /// stand alike under that one, so no rebuild, and no count of it, tells
    /// the principal of a move it may not see.
    pub(super) fn adopt(&mut self, moved: Moved) {
        match (moved.posture(), moved.readopted) {
            (true, _) => self.adopted = None,
            (false, Some(adopted)) => self.adopted = Some(adopted),
            (false, None) => {}
        }
    }

    /// Brings the rows to the commit `pinned` shows under `posture`. A
    /// refused update leaves them to be rebuilt.
    pub(super) fn update(
        &mut self,
        pinned: &Pinned,
        matcher: &Matcher<'_>,
        params: &[QueryParam],
        seen: &mut Option<Mark>,
    ) -> Result<(), Error> {
        let posture = matcher.posture;
        let now = Mark {
            branch: pinned.branch(),
            commit: pinned.commit(),
            posture,
        };
        self.touched = Touched::default();
        if let Some(fold) = self.fold.as_mut() {
            fold.begin();
        }
        let adopted = self.adopted.take();
        let at = seen.take().map(|at| match adopted == Some(posture) {
            true => Mark { posture, ..at },
            false => at,
        });
        let len = self
            .point
            .as_ref()
            .map_or_else(|| self.rows.len(), |p| p.rows.len());
        let transition = self.shared.clone().and_then(|shared| {
            Transition::new(
                shared,
                pinned.reader,
                matcher.decl.name(),
                params,
                at?,
                now,
                len,
            )
        });
        if let Some(point) = transition.as_ref().and_then(Transition::lookup) {
            self.install(point);
            *seen = Some(now);
            return Ok(());
        }
        let reading = Reading {
            matcher,
            order: Arc::new(query::order(matcher.decl)),
            work: issue_root_work(
                pinned.core.config.workers,
                pinned.core.config.execution_budget,
                CancellationSource::new().token(),
            ),
        };
        match at {
            Some(at) if at == now => {}
            Some(at) => match changed((pinned, &*pinned.view()?), matcher.footprint(), at, len)? {
                Some(rows) if rows.is_empty() => {}
                Some(rows) => self.apply(&reading, &rows)?,
                None => self.rebuild(&reading, transition)?,
            },
            None => self.rebuild(&reading, None)?,
        }
        if let Some(fold) = self.fold.as_mut() {
            self.touched.buckets = fold.buckets_touched();
        }
        *seen = Some(now);
        Ok(())
    }

    pub(super) fn point(&self) -> Option<&Point> {
        self.point.as_deref()
    }

    /// The first page of the admitted rows: one row past the page is
    /// listed so the page knows whether another follows.
    pub(super) fn page<E>(&self, pinned: &Pinned, paging: &Paging) -> Result<QueryPage<E>, Error> {
        let found = match &self.point {
            Some(point) => point
                .key
                .iter()
                .cloned()
                .zip(point.rows.iter().cloned())
                .collect(),
            None => self.rows.prefix(paging.limit().saturating_add(1)),
        };
        paging.page(pinned, (found, None), self.plan)
    }

    /// The first page for a consumer holding `held` that sees no handles.
    pub(super) fn arrived<E>(
        &self,
        decl: &QueryDecl,
        paging: &Paging,
        held: &[(EntityId, Slots)],
    ) -> QueryPage<E> {
        paging.arrived(decl, held, |rows| self.rows.prefix(rows), self.plan)
    }

    fn apply(&mut self, reading: &Reading<'_>, changed: &[EntityId]) -> Result<(), Error> {
        let mut rows = reading
            .matcher
            .changed_rows(changed, &reading.work)?
            .into_iter()
            .peekable();
        for &entity in changed {
            let found = match rows.next_if(|(row, _)| row.entity() == entity) {
                Some((row, slots)) if reading.matcher.admits(&slots)? => Some((row, slots)),
                Some(_) | None => None,
            };
            self.rows.remove(&reading.work, entity)?;
            if let Some(fold) = self.fold.as_mut() {
                fold.set(
                    &reading.work,
                    entity,
                    found.as_ref().map(|(_, slots)| slots),
                )?;
            }
            if let Some((row, mut slots)) = found {
                reading.matcher.show(&mut slots);
                self.rows
                    .insert(&reading.work, &reading.order, (row, slots))?;
            }
        }
        self.touched.rows = usize_to_u64(changed.len());
        Ok(())
    }

    fn rebuild(
        &mut self,
        reading: &Reading<'_>,
        transition: Option<Transition<'_>>,
    ) -> Result<(), Error> {
        let (rows, plan) = reading.matcher.candidates(&reading.work)?;
        let mut admitted = Vec::new();
        for (row, slots) in rows {
            if reading.matcher.admits(&slots)? {
                admitted.push((row, slots));
            }
        }
        if let Some(fold) = self.fold.as_mut() {
            let rows = (admitted.iter()).map(|(row, slots)| (row.entity(), slots));
            fold.rebuild(&reading.work, rows)?;
        }
        for (_, slots) in &mut admitted {
            reading.matcher.show(slots);
        }
        // A point has zero incremental budget. Its first actual change
        // therefore always rebuilds, including a transition to many rows.
        if self.shared.is_some() && admitted.len() <= 1 {
            let mut key = None;
            let mut rows = Vec::with_capacity(admitted.len());
            for (row, slots) in admitted {
                let position = reading
                    .order
                    .key(row.entity(), |field| query::slot(&slots, field));
                position.to_bytes()?;
                reading.work.charge(1, ChargedBytes::ZERO)?;
                key = Some(position);
                rows.push((row.entity(), slots));
            }
            let point = Arc::new(Point {
                rows: rows.into(),
                key,
                plan,
                patch: Default::default(),
            });
            if let Some(transition) = transition {
                transition.remember(point.clone());
            }
            self.install(point);
        } else {
            self.point = None;
            self.touched.rows = usize_to_u64(admitted.len());
            self.touched.rebuilt = true;
            self.rows.rebuild(&reading.work, &reading.order, admitted)?;
            self.plan = plan;
        }
        Ok(())
    }

    fn install(&mut self, point: Arc<Point>) {
        self.touched.rows = usize_to_u64(point.rows.len());
        self.touched.rebuilt = true;
        self.plan = point.plan;
        self.rows = Rows::new(true);
        self.point = Some(point);
    }
}

/// The rows `footprint` covers whose watched fields changed since `at`, on
/// its branch or the one the live handle followed its session to; `None`
/// when more of them changed than [`DensityAdaptive`] allows among
/// `admitted` rows, or `at` can no longer be read under the posture it
/// was evaluated under, or other authority decides the branch it is on
/// now, so the rows are rebuilt. No other row is disclosed or counted.
///
/// The commits delivered since `at` are not asked which rows they changed:
/// this one diff also covers an undo, a branch switch and rows changed and
/// changed back, and reads only what differs between the two commits.
pub(super) fn changed(
    (pinned, view): (&Pinned, &ReadView),
    footprint: &WatchFootprint,
    at: Mark,
    admitted: usize,
) -> Result<Option<Vec<EntityId>>, Error> {
    let reopened = pinned.core.reopen(at, pinned.reader)?;
    let Some(from) = reopened.filter(|from| from.posture == at.posture) else {
        return Ok(None);
    };
    if !discloses_alike(&from.view, view)? {
        return Ok(None);
    }
    let budget = DensityAdaptive::budget(admitted);
    let between = view.changed_rows_within(&from.view, footprint, budget);
    Ok(Unknown::Commit
        .absent(between.map_err(Error::from))?
        .flatten())
}
