//! The exact snapshot, audience and branch position of one review.
use crate::home::Fenced;
use crate::{Error, ReadHead, WorldRead};
use std::sync::Arc;
use worth_query_decl::lowering::{Declares, Entity, WorthEntity};
use worth_query_decl::EntityRef;
use worth_relational::{BranchHead, Reader, HEAD_WIRE_BYTES};
use worth_value::Timestamp;

// Canonical HeadWire text, a fixed-size reader binding, then a tag over both.
// The position includes the home, branch, commit and movement generation.
const REVIEW_DOMAIN: &[u8] = b"reviewed-head/v1";

fn reader_binding(reader: Reader, position: &[u8]) -> [u8; 32] {
    let purpose = reader.purpose().map(|p| p.get().to_le_bytes());
    worth_id::derive(
        worth_id::Domain::Cursor,
        &[
            b"reviewed-reader/v1",
            position,
            &reader.principal().to_le_bytes(),
            purpose.as_slice().as_flattened(),
        ],
    )
}

/// The position shown to one principal for one purpose. A decoded history
/// position alone cannot establish that the actor saw a revision.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReviewedHead {
    position: BranchHead,
    reader: Reader,
}

impl ReviewedHead {
    /// Verify the original audience and line without comparing revisions.
    /// Only keyed admission can decide whether movement matters.
    pub(crate) fn decode(
        bytes: &[u8],
        key: &worth_query_runtime::CursorKey,
        reader: Reader,
        current: BranchHead,
    ) -> Result<Self, Error> {
        let (payload, tag) = bytes
            .split_last_chunk::<32>()
            .ok_or(Error::foreign_view())?;
        let (wire, binding) = payload
            .split_last_chunk::<32>()
            .ok_or(Error::foreign_view())?;
        if wire.len() != HEAD_WIRE_BYTES * 2 {
            return Err(Error::foreign_view());
        }
        let text = std::str::from_utf8(wire).map_err(|_| Error::foreign_view())?;
        let position = BranchHead::from_wire(text.parse().map_err(|_| Error::foreign_view())?);
        if !worth_query_runtime::admit_review(
            key.authenticates(REVIEW_DOMAIN, payload, tag),
            position.same_home(&current),
            *binding == reader_binding(reader, wire),
            position.branch() == current.branch(),
        ) {
            return Err(Error::foreign_view());
        }
        Ok(Self { position, reader })
    }

    /// The branch position for history operations such as undo.
    pub fn position(&self) -> &BranchHead {
        &self.position
    }

    pub(crate) fn reader(&self) -> Reader {
        self.reader
    }

    /// Includes the audience and movement generation even on a speculative line.
    pub(crate) fn read_digest(&self) -> [u8; 32] {
        reader_binding(self.reader, &self.position.bind_request([0; 32]))
    }
}

/// A snapshot and its own conditional head, sampled together.
pub struct Shown<P> {
    head: ReviewedHead,
    pin: ReadHead<P>,
    as_of: Timestamp,
    view: Arc<()>,
}

impl<P> Shown<P> {
    pub(crate) fn from_view(
        core: &Arc<crate::home::Core>,
        reader: Reader,
        position: BranchHead,
        mut view: Fenced,
        as_of: Timestamp,
    ) -> Self {
        view.view = view.view.for_display(as_of);
        Self {
            head: ReviewedHead { position, reader },
            pin: ReadHead::from_view(core, view, reader),
            as_of,
            view: Arc::new(()),
        }
    }

    pub fn head(&self) -> &ReviewedHead {
        &self.head
    }
    /// Save this durable review before submitting the write. After a
    /// restart, recover it with `OpsSessionExt::decode_reviewed_head`
    /// using the same home key, principal, purpose and branch.
    pub fn review_token(&self) -> Result<Vec<u8>, Error> {
        let key = self.pin.pinned()?.core.cursor_key();
        let mut bytes = self.head.position.to_wire()?.to_string().into_bytes();
        let binding = reader_binding(self.head.reader, &bytes);
        bytes.extend_from_slice(&binding);
        let tag = key.tag(REVIEW_DOMAIN, &bytes);
        bytes.extend_from_slice(&tag);
        Ok(bytes)
    }

    pub fn pin(&self) -> &ReadHead<P> {
        &self.pin
    }
    pub fn as_of(&self) -> Timestamp {
        self.as_of
    }
    /// Whether the disclosed reads so far still stand at this offer's sample.
    /// Expired inputs remain inspectable without arming another wake.
    pub fn is_current(&self) -> Result<bool, Error> {
        Ok(self
            .pin
            .pinned()?
            .origin()
            .valid_until()?
            .is_none_or(|end| self.as_of < end))
    }

    /// Reduce alternatives at this offer's sample. Only the selected row
    /// contributes its deadline. Independent sibling reads remain armed.
    pub fn select<E: WorthEntity>(
        &self,
        choose: impl FnOnce(&WorldRead<'_, P>, Timestamp) -> Result<Option<EntityRef<E>>, Error>,
    ) -> Result<Option<EntityRef<E>>, Error>
    where
        P: Declares<Entity, E>,
    {
        let candidates = self.fresh_pin()?;
        let selected = choose(&WorldRead::lend(&candidates), self.as_of)?;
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

    fn fresh_pin(&self) -> Result<ReadHead<P>, Error> {
        let pinned = self.pin.pinned()?;
        let (posture, view) = pinned.disclosed()?;
        let fenced = Fenced {
            posture,
            view: view.for_display(self.as_of),
        };
        Ok(ReadHead::from_view(&pinned.core, fenced, pinned.reader))
    }

    pub(crate) fn same_offer(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.view, &other.view)
    }
}
