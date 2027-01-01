//! What a live page's frame tells: the rows that left, entered or changed
//! since the last frame. A change carries only the fields whose disclosed
//! value differs from the one last delivered, found by comparing the two
//! disclosures field by field, never from how the rows were stored: a
//! field the principal may not read is withheld alike before and after,
//! so a change to it is never told.

use std::collections::BTreeMap;
use std::marker::PhantomData;
use std::sync::Arc;

use worth_authz::DisclosedField;
use worth_id::{BranchId, EntityId};
use worth_query_decl::lowering::{Disclosed, FieldRef, FieldType, PageSpec, WorthRow};
use worth_relational::Reader;

use super::page::{advance, Held, State, Ties};
use super::Frame;
use crate::disclose::{DisclosedEntity, Slots};
use crate::home::Core;
use crate::query::{Paging, QueryPage};
use crate::session::{changed_fields, PageRows, Point};
use crate::Error;
use worth_query_runtime::{admit_page, PageAdmission};

type PageFrame<E> = Frame<QueryPage<E>, Vec<RowDelta<E>>>;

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
    fields: Vec<(usize, Option<DisclosedField>)>,
    row: PhantomData<fn() -> E>,
}

impl<E> Clone for FieldPatch<E> {
    fn clone(&self) -> Self {
        Self::detached(self.iter())
    }
}

impl<E> std::fmt::Debug for FieldPatch<E> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_map().entries(self.iter()).finish()
    }
}

impl<E> FieldPatch<E> {
    /// Both the decoder and iterator can observe storage identity. Copy
    /// only the disclosures being delivered, including their nested payloads.
    fn detached<'a>(changes: impl Iterator<Item = (usize, Option<&'a DisclosedField>)>) -> Self {
        Self {
            fields: changes
                .map(|(at, field)| (at, field.map(DisclosedField::detached)))
                .collect(),
            row: PhantomData,
        }
    }

    fn from_slots(after: &Slots, indices: impl Iterator<Item = usize>) -> Self {
        Self::detached(indices.map(|at| (at, after.get(at).and_then(Option::as_ref))))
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
        self.fields
            .iter()
            .map(|(field, now)| (*field, now.as_ref()))
    }

    fn apply(self, slots: &mut Slots) {
        for (field, now) in self.fields {
            if let Some(slot) = slots.get_mut(field) {
                *slot = now;
            }
        }
    }
}

impl<E: WorthRow> FieldPatch<E> {
    /// The field as the reader observes it now, when it changed; `None`
    /// when it did not. Read as [`DisclosedEntity::value`] reads it.
    pub fn get<T: FieldType, I>(
        &self,
        field: FieldRef<E, T, I>,
    ) -> Result<Option<Disclosed<T>>, Error> {
        let changed = self.fields.iter().find(|(at, _)| *at == field.index());
        changed
            .map(|(_, now)| {
                Ok(worth_query_decl::lowering::disclosed_slot(
                    now.as_ref(),
                    field.name(),
                )?)
            })
            .transpose()
    }
}

/// Every field of an entering row is delivered, just as in a reset.
fn enter<E>(at: usize, entity: EntityId, slots: &Slots) -> RowDelta<E> {
    let fields = slots
        .iter()
        .map(|slot| slot.as_ref().map(DisclosedField::detached))
        .collect();
    RowDelta::Enter {
        at,
        row: DisclosedEntity::new(entity, fields),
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
        return Frame::Reset(page.detached());
    }
    let mut deltas: Vec<RowDelta<E>> = (last.iter())
        .filter(|(entity, _)| !after.contains_key(entity))
        .map(|(entity, _)| RowDelta::Leave(*entity))
        .collect();
    for (at, (entity, slots)) in now.iter().enumerate() {
        match before.get(entity) {
            None => deltas.push(enter(at, *entity, slots)),
            Some(seen) => {
                let fields = FieldPatch::from_slots(slots, changed_fields(seen, slots));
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

/// At most one leave and one enter, or an update. Matching deliveries
/// share the diff computation, but each owns its changed values.
fn point_frame<E>(last: &PageRows, point: &Point) -> PageFrame<E> {
    if let ([(old, before)], [(entity, after)]) = (&**last, &*point.rows)
        && old == entity
    {
        let (baseline, indices) = point
            .patch
            .get_or_init(|| (last.clone(), changed_fields(before, after).collect()));
        let fields = if baseline == last {
            FieldPatch::from_slots(after, indices.iter().copied())
        } else {
            FieldPatch::from_slots(after, changed_fields(before, after))
        };
        return Frame::Delta(vec![RowDelta::Update {
            entity: *entity,
            fields,
        }]);
    }
    let left = last.iter().map(|(id, _)| RowDelta::Leave(*id));
    let entered = point.rows.iter().map(|(id, slots)| enter(0, *id, slots));
    Frame::Delta(left.chain(entered).collect())
}

/// The page `Q` admits at the branch's head as the reader observes it,
/// with the fold when there is one; the frame, unless it repeats what was
/// last evaluated, or the reader's posture moved while it ran: then it is
/// discarded and the request fails without publishing.
pub(super) fn evaluate_page<P, Q: PageSpec>(
    audience: &(Arc<Core>, BranchId, Reader),
    state: &mut State<'_>,
) -> Result<Option<PageFrame<Q::From>>, Error> {
    let (snapshot, posture, paging) =
        advance::<P, Q, _>(audience, state, |pinned, matcher, params| {
            Paging::new(pinned, matcher.decl, params)
        })?;
    let pinned = snapshot.pinned()?;
    let point = state.admitted.point();
    let folded = state.admitted.folded();
    let last = match &*state.held {
        Some(Held::Page { rows, folded, .. }) => Some((rows, *folded)),
        Some(Held::Groups(_)) | None => None,
    };
    let page = || match state.ties {
        Ties::Handle => state.admitted.page::<Q::From>(pinned, &paging),
        Ties::Arrival => {
            let held = last.map_or(&[][..], |(rows, _)| rows);
            Ok(state.admitted.arrived(&Q::QUERY, &paging, held))
        }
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
    let next = built.as_ref().and_then(|page| page.next().cloned());
    let repeats = last.is_some_and(|(prior, total)| *prior == rows && total == folded)
        && matches!(&*state.held,Some(Held::Page{next:previous,..}) if previous==&next);
    match admit_page(pinned.holds(posture)?, repeats) {
        PageAdmission::Deliver => {
            let frame = match (last, point) {
                (Some((last, _)), Some(point)) if last.len() <= 1 => point_frame(last, point),
                (last, _) => {
                    let page = match built {
                        Some(page) => page,
                        None => page()?,
                    };
                    match last {
                        Some((last, _)) => frame(last, &rows, page),
                        None => Frame::Reset(page.detached()),
                    }
                }
            };
            *state.held = Some(Held::Page { rows, folded, next });
            Ok(Some(frame))
        }
        PageAdmission::Suppress => Ok(Some(Frame::Quiet)),
        PageAdmission::Reevaluate => Ok(None),
    }
}
