//! What a live page's frame tells: the rows that left, entered or changed
//! since the last frame. A change carries only the fields whose disclosed
//! value differs from the one last delivered, found by comparing the two
//! disclosures field by field, never from how the rows were stored: a
//! field the principal may not read is withheld alike before and after,
//! so a change to it is never told.

use std::collections::BTreeMap;
use std::marker::PhantomData;

use std::sync::{Arc, OnceLock};

use worth_authz::DisclosedField;
use worth_id::{BranchId, EntityId};
use worth_query_decl::{Disclosed, FieldRef, FieldType, WorthQuery, WorthRow};
use worth_relational::Reader;

use super::page::{advance, Held, State};
use super::{Frame, PageFrame};
use crate::disclose::{observed, DisclosedEntity, Slots};
use crate::home::Core;
use crate::kernel::{admit_page, PageAdmission};
use crate::query::{Paging, QueryPage};
use crate::session::{FieldChanges, PageRows, Point};
use crate::Error;

/// How one row of a live page changed since the last frame.
#[derive(Clone, Debug)]
pub enum RowDelta<E> {
    /// The row entered the page at position `at` of the page now.
    Enter { at: usize, row: DisclosedEntity<E> },
    /// A row on the page whose disclosed fields `fields` changed.
    Update {
        entity: EntityId,
        fields: FieldPatch<E>,
    },
    /// The row left the page.
    Leave(EntityId),
}

impl<E> RowDelta<E> {
    /// Applies the delta to the rows the frames before it built: a frame's
    /// deltas applied in turn to the rows of the last `Reset` rebuild the
    /// page it describes.
    pub fn apply(self, rows: &mut Vec<DisclosedEntity<E>>) {
        match self {
            Self::Leave(entity) => rows.retain(|row| row.entity() != entity),
            Self::Enter { at, row } => rows.insert(at.min(rows.len()), row),
            Self::Update { entity, fields } => {
                if let Some(held) = rows.iter_mut().find(|held| held.entity() == entity) {
                    fields.apply(held.slots_mut());
                }
            }
        }
    }
}

/// The fields of one row of `E` whose disclosure changed, each as it is
/// disclosed now; `None` where the field now holds nothing.
pub struct FieldPatch<E> {
    fields: FieldChanges,
    // A cache hit depends on the raw commit, which may have moved only
    // through hidden edits. References handed to callers must never alias
    // across deliveries based on that hit. Materialize only for iteration.
    exposed: OnceLock<Box<[(usize, Option<DisclosedField>)]>>,
    row: PhantomData<fn() -> E>,
}

impl<E> Clone for FieldPatch<E> {
    fn clone(&self) -> Self {
        Self::new(self.fields.clone())
    }
}

impl<E> std::fmt::Debug for FieldPatch<E> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_map().entries(self.iter()).finish()
    }
}

impl<E> FieldPatch<E> {
    fn new(fields: FieldChanges) -> Self {
        Self {
            fields,
            exposed: OnceLock::new(),
            row: PhantomData,
        }
    }

    /// The fields whose disclosure differs between `before` and `after`.
    fn between(before: &Slots, after: &Slots) -> Self {
        let width = before.len().max(after.len());
        let fields = (0..width)
            .filter_map(|field| {
                let now = after.get(field).and_then(Option::as_ref);
                (before.get(field).and_then(Option::as_ref) != now).then(|| (field, now.cloned()))
            })
            .collect();
        Self::new(fields)
    }

    /// How many fields changed.
    pub fn len(&self) -> usize {
        self.fields.len()
    }

    pub fn is_empty(&self) -> bool {
        self.fields.is_empty()
    }

    /// Each changed field's index, and its disclosure now.
    pub fn iter(&self) -> impl Iterator<Item = (usize, Option<&DisclosedField>)> + '_ {
        let exposed = self.exposed.get_or_init(|| self.fields.as_ref().into());
        exposed.iter().map(|(field, now)| (*field, now.as_ref()))
    }

    fn apply(self, slots: &mut Slots) {
        for (field, now) in self.fields.iter().cloned() {
            if let Some(slot) = slots.get_mut(field) {
                *slot = now;
            }
        }
    }
}

impl<E: WorthRow> FieldPatch<E> {
    /// The field as the reader observes it now, when it changed; `None`
    /// when it did not. Read as [`DisclosedEntity::value`] reads it.
    pub fn get<T: FieldType, const I: u16>(
        &self,
        field: FieldRef<E, T, I>,
    ) -> Result<Option<Disclosed<T>>, Error> {
        let changed = self.fields.iter().find(|(at, _)| *at == field.index());
        changed.map(|(_, now)| observed(now.as_ref())).transpose()
    }
}

/// The frame that brings a consumer holding `last` to `page`, whose rows
/// are `now`: `Reset` when rows both hold changed order; otherwise every
/// row that left, then every row that entered or changed, in the page's
/// order, so applying them in turn rebuilds the page. A fold that moved
/// with no row changing delivers an empty `Delta`.
fn frame<E>(
    last: &[(EntityId, Slots)],
    now: &[(EntityId, Slots)],
    page: QueryPage<E>,
) -> PageFrame<E> {
    let before: BTreeMap<EntityId, &Slots> = (last.iter()).map(|(e, s)| (*e, s)).collect();
    let after: BTreeMap<EntityId, &Slots> = (now.iter()).map(|(e, s)| (*e, s)).collect();
    let kept = |rows: &[(EntityId, Slots)], other: &BTreeMap<EntityId, &Slots>| {
        (rows.iter())
            .filter(|(entity, _)| other.contains_key(entity))
            .map(|(entity, _)| *entity)
            .collect::<Vec<_>>()
    };
    if kept(last, &after) != kept(now, &before) {
        return Frame::Reset(page);
    }
    let mut deltas: Vec<RowDelta<E>> = (last.iter())
        .filter(|(entity, _)| !after.contains_key(entity))
        .map(|(entity, _)| RowDelta::Leave(*entity))
        .collect();
    for (at, (row, (entity, slots))) in page.into_rows().into_iter().zip(now).enumerate() {
        match before.get(entity) {
            None => deltas.push(RowDelta::Enter { at, row }),
            Some(seen) => {
                let fields = FieldPatch::between(seen, slots);
                if !fields.is_empty() {
                    deltas.push(RowDelta::Update {
                        entity: *entity,
                        fields,
                    });
                }
            }
        }
    }
    Frame::Delta(deltas)
}

/// At most one leave and one enter, or an update. The public frame owns
/// its vector, but matching updates all borrow the same immutable patch.
fn point_frame<E>(last: &PageRows, point: &Point) -> PageFrame<E> {
    if let ([(old, before)], [(entity, after)]) = (&**last, &*point.rows)
        && old == entity
    {
        let (baseline, fields) = point
            .patch
            .get_or_init(|| (last.clone(), FieldPatch::<E>::between(before, after).fields));
        let fields = if baseline == last {
            FieldPatch::new(fields.clone())
        } else {
            FieldPatch::between(before, after)
        };
        return Frame::Delta(vec![RowDelta::Update {
            entity: *entity,
            fields,
        }]);
    }
    let left = last.iter().map(|(id, _)| RowDelta::Leave(*id));
    let entered = point.rows.iter().map(|(id, slots)| RowDelta::Enter {
        at: 0,
        row: DisclosedEntity::new(*id, slots.clone()),
    });
    Frame::Delta(left.chain(entered).collect())
}

/// The page `Q` admits at the branch's head as the reader observes it,
/// with the fold when there is one; the frame, unless it repeats what was
/// last evaluated, or the reader's posture moved while it ran: then it is
/// discarded and a retry is owed. When an earlier evaluation of the same
/// poll left a frame the consumer has not been handed (`superseding`),
/// this one replaces it, so it resets to the page.
pub(super) fn evaluate_page<P, Q: WorthQuery>(
    audience: &(Arc<Core>, BranchId, Reader),
    state: &mut State<'_>,
    superseding: bool,
) -> Result<Option<PageFrame<Q::From>>, Error> {
    let (snapshot, posture, paging) =
        advance::<P, Q, _>(audience, state, |pinned, matcher, params| {
            Paging::new(pinned, matcher.decl, params)
        })?;
    let pinned = snapshot.pinned();
    let point = state.admitted.point();
    let page = || state.admitted.page::<Q::From>(pinned, &paging);
    let folded = state.admitted.folded();
    let last = match &*state.held {
        Some(Held::Page { rows, folded }) => Some((rows, *folded)),
        Some(Held::Groups(_)) | None => None,
    };
    let (rows, built) = match point {
        Some(point) => (point.rows.clone(), None),
        None => {
            let page = page()?;
            let rows = page
                .rows()
                .iter()
                .map(|row| (row.entity(), row.slots().clone()))
                .collect();
            (rows, Some(page))
        }
    };
    let repeats = last.is_some_and(|(prior, total)| *prior == rows && total == folded);
    match admit_page(pinned.posture()? == posture, repeats) {
        PageAdmission::Deliver => {
            let frame = match (last.filter(|_| !superseding), point) {
                (Some((last, _)), Some(point)) if last.len() <= 1 => point_frame(last, point),
                (last, _) => {
                    let page = match built {
                        Some(page) => page,
                        None => page()?,
                    };
                    match last {
                        Some((last, _)) => frame(last, &rows, page),
                        None => Frame::Reset(page),
                    }
                }
            };
            *state.held = Some(Held::Page { rows, folded });
            Ok(Some(frame))
        }
        PageAdmission::Suppress => Ok(None),
        PageAdmission::Reevaluate => {
            state.admitted.invalidate();
            *state.retry = true;
            Ok(None)
        }
    }
}
