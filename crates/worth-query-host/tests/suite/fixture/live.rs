//! What a consumer of a live query holds: the page rebuilt from the
//! frames it delivers, applied in turn as any consumer would, so every
//! assertion on it also holds the frames to the page they describe.

use std::ops::{Deref, DerefMut};

use worth_query_decl::lowering::WorthQuery;
use worth_query_host::{DisclosedEntity, Error, Frame, Live, Paged, RowDelta, Unfolded};

/// What one poll showed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Seen {
    /// A frame arrived; the page now holds this many rows.
    Rows(usize),
    Pending,
    Quiet,
}

/// A live query and the page its frames built.
pub struct Held<P, Q: WorthQuery, F = Unfolded> {
    live: Live<P, Q, F>,
    rows: Vec<DisclosedEntity<Q::From>>,
}

impl<P, Q: WorthQuery, F: Paged> Held<P, Q, F> {
    pub fn new(live: Live<P, Q, F>) -> Self {
        Self {
            live,
            rows: Vec::new(),
        }
    }

    /// Polls once and applies the frame.
    pub fn try_poll(&mut self) -> Result<Seen, Error> {
        Ok(match self.live.poll()? {
            Frame::Reset(page) => {
                self.rows = page.into_rows();
                Seen::Rows(self.rows.len())
            }
            Frame::Delta(deltas) => {
                deltas.into_iter().for_each(|delta| self.apply(delta));
                Seen::Rows(self.rows.len())
            }
            Frame::Pending { .. } => Seen::Pending,
            Frame::Quiet => Seen::Quiet,
        })
    }

    pub fn poll(&mut self) -> Seen {
        self.try_poll().unwrap()
    }

    /// The rows the page holds after a poll that delivered a frame.
    pub fn delivered(&mut self) -> Option<usize> {
        match self.poll() {
            Seen::Rows(rows) => Some(rows),
            Seen::Pending | Seen::Quiet => None,
        }
    }

    pub fn rows(&self) -> &[DisclosedEntity<Q::From>] {
        &self.rows
    }

    /// Applies `delta`, after holding it to the page it changes.
    fn apply(&mut self, delta: RowDelta<Q::From>) {
        let held = |entity| self.rows.iter().any(|row| row.entity() == entity);
        match &delta {
            RowDelta::Leave(entity) => {
                assert!(held(*entity), "a row leaves only a page holding it")
            }
            RowDelta::Enter { at, row } => assert!(
                !held(row.entity()) && *at <= self.rows.len(),
                "a row enters a page lacking it, at a place the page has"
            ),
            RowDelta::Update { entity, fields } => assert!(
                held(*entity) && !fields.is_empty(),
                "an update names a held row and a field that changed"
            ),
        }
        delta.apply(&mut self.rows);
    }
}

impl<P, Q: WorthQuery, F> Deref for Held<P, Q, F> {
    type Target = Live<P, Q, F>;

    fn deref(&self) -> &Self::Target {
        &self.live
    }
}

impl<P, Q: WorthQuery, F> DerefMut for Held<P, Q, F> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.live
    }
}
