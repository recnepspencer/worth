//! Recheck live authority at publication and poll, including grant windows.
//! A hidden relation move with unchanged rights is adopted silently.
//! A visible placement resets rows. Lost or undecidable rights also
//! invalidate every pending publication head.

use std::borrow::Cow;
use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};

use worth_authz::{Ability, Audience, Disclosure, FactReader, RowRef};
use worth_id::{BranchId, EntityId};
use worth_value::Timestamp;

use super::{scope_of, BranchRoutes, Live, Subscription, Watch};
use crate::shown::Transition;
use crate::{Error, Home};
use worth_relational::{directory_key, moves_relation, DbRoot, Facts, RowSpace, Schema};
use worth_relational::{named, reached, RowChange, SystemCluster};
use worth_relational::{posture_of, AuthorityPosture};

/// One publication's expansion. Only the structural reach is shared.
/// Each audience still checks its own disclosure on both heads.
pub(crate) struct Touched<'a> {
    branch: Option<BranchId>,
    pub(crate) rows: Option<Cow<'a, [RowChange]>>,
    settled: BTreeSet<EntityId>,
    edges: OnceCell<Vec<&'a RowChange>>,
    changes: &'a [RowChange],
    affected: OnceCell<Result<Option<BTreeSet<EntityId>>, Error>>,
}

impl<'a> Touched<'a> {
    pub(crate) fn of(schema: &Schema, transition: &'a Transition) -> Self {
        let step = &transition.staged;
        let changes = step.changes.as_slice();
        let mut settled = BTreeSet::new();
        let rows = step.branch.and_then(|branch| {
            let (Ok(old), Ok(new)) = (
                transition.before.head(branch),
                transition.after.head(branch),
            ) else {
                return Some(Cow::Borrowed(changes));
            };
            let sides = [&old.snapshot.rows, &new.snapshot.rows];
            let (extra, all) = schema.regrounded(changes, sides).ok()?;
            settled = all;
            Some(if extra.is_empty() {
                Cow::Borrowed(changes)
            } else {
                Cow::Owned(changes.iter().cloned().chain(extra).collect())
            })
        });
        Self {
            branch: step.branch,
            rows,
            changes,
            settled,
            edges: OnceCell::new(),
            affected: OnceCell::new(),
        }
    }

    fn edges(&self, schema: &Schema) -> &[&RowChange] {
        self.edges.get_or_init(|| {
            let decides = moves_relation(schema);
            self.changes
                .iter()
                .filter(|change| {
                    change.key.cluster() == SystemCluster::RelationOut.id() && decides(change)
                })
                .collect()
        })
    }

    fn affected(
        &self,
        schema: &Schema,
        sides: (&RowSpace, &RowSpace),
    ) -> Result<Option<&BTreeSet<EntityId>>, Error> {
        self.affected
            .get_or_init(|| {
                if self.rows.is_none() {
                    return Ok(None);
                }
                let policy = schema.policy();
                let decides = moves_relation(schema);
                let keys = self.changes.iter().filter(|c| decides(c)).map(|c| &c.key);
                let Some(mut entities) = reached(policy, sides, keys, policy.traversal_budget())?
                else {
                    return Ok(None);
                };
                // Directory moves already contributed their complete reverse
                // image. Only policy paths can add further witnesses.
                let mut moved = BTreeSet::new();
                for change in self.changes {
                    let id = change.key.entity();
                    if change.key == directory_key(id)
                        && change.before.is_some()
                        && change.after.is_some()
                    {
                        moved.insert(id);
                    }
                }
                let remaining = entities.difference(&moved).copied();
                let extra = schema.settled_from(remaining, [sides.0, sides.1])?;
                entities.extend(extra);
                entities.extend(&self.settled);
                Ok(Some(entities))
            })
            .as_ref()
            .map(Option::as_ref)
            .map_err(Clone::clone)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Impact {
    Hidden,
    Placement,
    DisclosedEdge,
    Widened,
    Reset,
}

impl Watch {
    /// Takes `posture` as the audience's now, `None` when it could not be
    /// decided: answers whether it moved, leaving the watch lagged if so.
    pub(super) fn repost(
        &mut self,
        id: u64,
        (schema, routes): (&Schema, &mut BranchRoutes),
        posture: Option<AuthorityPosture>,
        impact: Impact,
    ) -> bool {
        let moved = posture != Some(self.posture);
        if let Some(posture) = posture {
            routes.rekey(schema, (id, self), posture);
            self.posture = posture;
        }
        if moved {
            self.interrupt(impact);
        }
        moved
    }

    fn interrupt(&mut self, impact: Impact) {
        for (_, listener) in self.interests_mut() {
            listener.interrupted = true;
            listener.lagged += 1;
            listener.placement_resets += u64::from(impact != Impact::Reset);
            listener.widened |= impact == Impact::Widened;
        }
    }

    /// Takes `posture` as the audience's now without counting a lag: it
    /// differs from the held one only by what the audience cannot observe.
    fn adopt(
        &mut self,
        id: u64,
        (schema, routes): (&Schema, &mut BranchRoutes),
        posture: AuthorityPosture,
    ) {
        routes.rekey(schema, (id, self), posture);
        self.posture = posture;
        for (_, listener) in self.interests_mut() {
            listener.readopted = true;
        }
    }
}

impl Live {
    /// Leaves every subscription to `branch` lagged.
    pub(super) fn interrupt_branch(&mut self, branch: BranchId) -> Vec<worth_signal::Wakes> {
        let mut woken = Vec::new();
        let watches = self.watches.values_mut();
        for watch in watches.filter(|watch| watch.branch == branch && !watch.entry_only()) {
            watch.interrupt(Impact::Reset);
            woken.extend(watch.interests().filter_map(|(_, i)| i.wake()));
        }
        woken
    }
}

impl Home {
    /// Physical watch rechecks during publication, for operator diagnostics.
    pub fn live_posture_checks(&self) -> Result<u64, Error> {
        Ok(self
            .shared
            .live
            .lock()
            .map_err(|_| Error::Poisoned)?
            .posture_checks)
    }

    /// Re-decides, on `after`, the posture of every subscription `change`
    /// may have moved, and defers each wake until publication, unless
    /// only its branch's relation epoch moved without a visible change.
    pub(crate) fn live_postures_moved(
        &self,
        live: &mut Live,
        transition: &Transition,
        touched: &Touched<'_>,
        interrupted: &mut BTreeMap<u64, Impact>,
        woken: &mut Vec<worth_signal::Wakes>,
    ) {
        if live.watches.is_empty() {
            return;
        }
        let Some(change) = &transition.change else {
            return;
        };
        let (before, after) = (&*transition.before, &*transition.after);
        let at = self.now().ok();
        let affected = at.and_then(|at| live.authority.affected_watches(transition, at));
        let policy = self.shared.schema.policy();
        let mut recheck = |id, watch: &mut Watch| {
            live.posture_checks = live.posture_checks.saturating_add(1);
            let audience = at.map(|at| watch.reader.on(watch.branch, at));
            if watch.entry_only() {
                if change.authority {
                    live.authority
                        .recheck_entry(id, watch, after, &self.shared.schema, audience);
                }
                return;
            }
            let state = audience
                .and_then(|a| super::authority::observe(after, &self.shared.schema, a, false).ok());
            let now = live.authority.update(id, watch, state);
            let routes = live.ranges.entry(watch.branch).or_default();
            let posture = |root: &DbRoot| {
                let head = root.head(watch.branch).ok()?;
                posture_of(root, policy, audience?, &head).ok()
            };
            let impact = if !change.authority
                && touched.branch == Some(watch.branch)
                && posture(before) == Some(watch.posture)
                && let Some(audience) = audience
                && now.is_some()
            {
                self.sees_any(audience, (before, after), touched)
                    .unwrap_or(Impact::Reset)
            } else {
                Impact::Reset
            };
            if let (Impact::Hidden, Some(now)) = (impact, now) {
                watch.adopt(id, (&self.shared.schema, routes), now);
            } else if watch.repost(id, (&self.shared.schema, routes), now, impact) {
                interrupted.insert(id, impact);
                if change.authority && lost_assignment(watch, before, after).unwrap_or(false) {
                    for (_, interest) in watch.interests_mut() {
                        interest.withdrawn = true;
                    }
                }
                woken.extend(watch.interests().filter_map(|(_, i)| i.wake()));
            }
        };
        if let Some(ids) = affected {
            for id in ids {
                if let Some(watch) = live.watches.get_mut(&id) {
                    recheck(id, watch);
                }
            }
        } else {
            for (&id, watch) in &mut live.watches {
                if change.authority || change.branches.binary_search(&watch.branch).is_ok() {
                    recheck(id, watch);
                }
            }
        }
    }

    /// Visible class births and deletions reset streams even at a stable epoch.
    pub(super) fn class_placements(
        &self,
        live: &mut Live,
        transition: &Transition,
        touched: &Touched<'_>,
        interrupted: &BTreeMap<u64, Impact>,
        audience_at: Option<Timestamp>,
        wakes: &mut Vec<worth_signal::Wakes>,
    ) {
        if touched.edges(&self.shared.schema).is_empty() {
            return;
        }
        let roots = (&*transition.before, &*transition.after);
        for (id, watch) in &mut live.watches {
            if interrupted.contains_key(id)
                || Some(watch.branch) != touched.branch
                || watch.entry_only()
            {
                continue;
            }
            let impact = audience_at.and_then(|at| {
                let audience = watch.reader.on(watch.branch, at);
                self.sees_any(audience, roots, touched).ok()
            });
            if impact != Some(Impact::Hidden) {
                watch.interrupt(impact.unwrap_or(Impact::Reset));
                wakes.extend(watch.interests().filter_map(|(_, i)| i.wake()));
            }
        }
    }

    /// Whether any readable row gained or lost rights, including field
    /// capabilities. Visible placements and deciding edge writes also
    /// require resync, even when rights stay the same.
    pub(super) fn sees_any(
        &self,
        audience: Audience,
        roots: (&DbRoot, &DbRoot),
        touched: &Touched<'_>,
    ) -> Result<Impact, Error> {
        let changed = self.with_live_disclosures(
            audience,
            roots,
            Some(Impact::Hidden),
            |(old, new), (before, after)| {
                let visible = |rows, disclosure: &Disclosure<'_>, entity| -> Result<_, Error> {
                    let Some(scope) = scope_of(rows, entity)? else {
                        return Ok(None);
                    };
                    let rights = disclosure.rights(RowRef::new(entity, scope))?;
                    Ok(rights.contains(Ability::Read).then_some((scope, rights)))
                };
                // A merge can restamp a disclosed policy edge without
                // changing rights. Check both endpoints and the optional
                // identity together under the authority of that snapshot.
                let mut impact = Impact::Hidden;
                for change in touched.edges(&self.shared.schema) {
                    if edge_visible(change, (old, new), (before, after))? {
                        impact = Impact::DisclosedEdge;
                        break;
                    }
                }
                // At a stable epoch only children entering or leaving the
                // class with their rows can change deciding edges. Both
                // images were checked above, so skip their siblings.
                if old.relation_epoch == new.relation_epoch {
                    return Ok(Some(impact));
                }
                let sides = (&old.snapshot.rows, &new.snapshot.rows);
                let Some(entities) = touched.affected(&self.shared.schema, sides)? else {
                    return Ok(None);
                };
                for &entity in entities {
                    let prior = visible(&old.snapshot.rows, before, entity)?;
                    let current = visible(&new.snapshot.rows, after, entity)?;
                    if prior == current {
                        continue;
                    }
                    // Births and deletions are data. A surviving holder whose
                    // visible rights changed invalidates the earlier disclosure
                    // in either direction, even if its fields did not change.
                    if prior.map(|(_, rights)| rights) != current.map(|(_, rights)| rights)
                        && scope_of(&old.snapshot.rows, entity)?.is_some()
                        && scope_of(&new.snapshot.rows, entity)?.is_some()
                    {
                        // Only a loss invalidates queued heads. Keep looking
                        // after a gain because another holder may lose rights.
                        if let Some((_, now)) = current
                            && prior.is_none_or(|(_, was)| now.covers(was))
                        {
                            impact = Impact::Widened;
                            continue;
                        }
                        return Ok(Some(Impact::Reset));
                    }
                    if impact == Impact::Hidden {
                        impact = Impact::Placement;
                    }
                }
                Ok(Some(impact))
            },
        )?;
        Ok(changed.unwrap_or(Impact::Reset))
    }
}

// Only a membership removal is an assignment withdrawal. A grant
// revocation or a suspended directory principal remains a revocation.
fn lost_assignment(watch: &Watch, before: &DbRoot, after: &DbRoot) -> Result<bool, Error> {
    let groups = |root: &DbRoot| -> Result<Vec<EntityId>, Error> {
        let head = root.head(watch.branch)?;
        let facts = Facts::new(&root.home_rows, &head.snapshot.rows);
        let mut ids = Vec::new();
        facts.groups_of(watch.reader.principal(), &mut ids);
        facts.settle()?;
        Ok(ids)
    };
    let now = groups(after)?;
    Ok(groups(before)?.iter().any(|g| !now.contains(g)))
}

impl Subscription {
    /// A direct assignment was removed since admission, including a
    /// remove followed by re-add before the next socket turn.
    pub fn assignment_withdrawn(&self) -> Result<bool, Error> {
        self.with(|w| Ok(w.interest(self.interest)?.withdrawn))
    }

    /// The current posture if this interest has had continuous authority
    /// since it opened. A silent adoption keeps continuity. Polling never
    /// consumes this fence, and a grant boundary needs no commit to trip it.
    pub fn continuous_posture(&self) -> Result<Option<AuthorityPosture>, Error> {
        self.with(|watch| {
            let current = self.home.posture(watch.branch, watch.reader)?;
            let interrupted = watch.interest(self.interest)?.interrupted;
            Ok((!interrupted && current == watch.posture).then_some(current))
        })
    }

    /// The first instant after now at which the audience's posture on the
    /// branch moves with no commit at all; `None` when none lies ahead. A
    /// poll at or after it finds the subscription lagged.
    pub fn next_posture_boundary(&self) -> Result<Option<Timestamp>, Error> {
        let (branch, reader) = self.with(|watch| Ok((watch.branch, watch.reader)))?;
        self.home.next_posture_boundary(branch, reader)
    }
}

/// The endpoints and any edge identity must be visible together on one side.
pub(super) fn edge_visible(
    change: &RowChange,
    (old, new): (&worth_relational::CommitNode, &worth_relational::CommitNode),
    (before, after): (&Disclosure<'_>, &Disclosure<'_>),
) -> Result<bool, Error> {
    for (rows, disclosure, cell) in [
        (
            &old.snapshot.rows,
            before,
            change.before.as_ref().map(|row| row.cell()),
        ),
        (&new.snapshot.rows, after, change.after.as_ref()),
    ] {
        let Some(cell) = cell else { continue };
        let visible = |entity| -> Result<bool, Error> {
            let Some(scope) = scope_of(rows, entity)? else {
                return Ok(false);
            };
            Ok(disclosure
                .rights(RowRef::new(entity, scope))?
                .contains(Ability::Read))
        };
        if visible(change.key.entity())?
            && visible(change.key.item())?
            && named(cell).map(visible).transpose()?.unwrap_or(true)
        {
            return Ok(true);
        }
    }
    Ok(false)
}
