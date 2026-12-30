//! The exact snapshot, audience and branch position of one review.
use crate::home::Fenced;
use crate::{Error, PinnedSnapshot, PreviewSnapshot};
use std::sync::Arc;
use worth_query_decl::{Declares, Entity, EntityRef, WorthEntity};
use worth_relational::BranchHead;
use worth_value::Timestamp;

/// An opaque identity for one offered state. Clone it into a job's question.
#[derive(Clone, Debug)]
pub struct ViewKey(Arc<()>);

impl PartialEq for ViewKey {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for ViewKey {}

/// The position shown to one principal for one purpose. A decoded history
/// position alone cannot establish that the actor saw a revision.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReviewedHead {
    position: BranchHead,
    reader: worth_relational::Reader,
}

impl ReviewedHead {
    /// The branch position for history operations such as undo.
    pub fn position(&self) -> &BranchHead {
        &self.position
    }

    pub(crate) fn reader(&self) -> worth_relational::Reader {
        self.reader
    }
}

/// A snapshot and its own conditional head, sampled together.
pub struct Shown<P> {
    head: ReviewedHead,
    pin: PinnedSnapshot<P>,
    as_of: Timestamp,
    view: ViewKey,
}

impl<P> Shown<P> {
    pub(crate) fn from_view(
        core: &Arc<crate::home::Core>,
        reader: worth_relational::Reader,
        position: BranchHead,
        mut view: Fenced,
        as_of: Timestamp,
    ) -> Self {
        view.view = view.view.for_display(as_of);
        Self {
            head: ReviewedHead { position, reader },
            pin: PinnedSnapshot::from_view(core, view, reader),
            as_of,
            view: ViewKey(Arc::new(())),
        }
    }

    pub fn head(&self) -> &ReviewedHead {
        &self.head
    }
    pub fn pin(&self) -> &PinnedSnapshot<P> {
        &self.pin
    }
    pub fn as_of(&self) -> Timestamp {
        self.as_of
    }
    /// Reduce alternatives at this offer's sample. Only the selected row
    /// contributes its deadline. Independent sibling reads remain armed.
    pub fn select<E: WorthEntity>(
        &self,
        choose: impl FnOnce(&PreviewSnapshot<'_, P>, Timestamp) -> Result<Option<EntityRef<E>>, Error>,
    ) -> Result<Option<EntityRef<E>>, Error>
    where
        P: Declares<Entity, E>,
    {
        let candidates = self.fresh_pin()?;
        let selected = choose(&PreviewSnapshot::lend(&candidates), self.as_of)?;
        if let Some(row) = selected {
            self.pin.view(row)?;
        }
        Ok(selected)
    }

    pub(crate) fn reoffer(&self) -> Result<Self, Error> {
        Ok(Self {
            head: self.head,
            pin: self.fresh_pin()?,
            as_of: self.as_of,
            view: self.view.clone(),
        })
    }

    fn fresh_pin(&self) -> Result<PinnedSnapshot<P>, Error> {
        let pinned = self.pin.pinned()?;
        let (posture, view) = pinned.disclosed()?;
        let fenced = Fenced {
            posture,
            view: view.for_display(self.as_of),
        };
        Ok(PinnedSnapshot::from_view(
            &pinned.core,
            fenced,
            pinned.reader,
        ))
    }

    pub fn view(&self) -> &ViewKey {
        &self.view
    }
}
