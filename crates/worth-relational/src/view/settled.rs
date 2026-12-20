//! The head a sealed commit would publish, read before (and instead of)
//! publishing it: its delta applied in memory to the root it began on.

use std::sync::Arc;

use worth_authz::Audience;

use super::ReadView;
use crate::commit::{DbRoot, Prepared};
use crate::schema::Schema;
use crate::Error;

impl Prepared {
    /// `audience`'s view of `root`, the root this sealed commit began on
    /// with its delta applied and never published. The view is held by
    /// this commit's own session and snapshot pin: they retain the head
    /// the commit began on, never a commit no root of the home names.
    pub fn settled_view(
        &self,
        schema: Schema,
        root: Arc<DbRoot>,
        audience: Audience,
    ) -> Result<ReadView, Error> {
        let (session, pin) = &self.held;
        let mut view = ReadView::at(schema, root, audience, None)?;
        view.held = Some((session.snapshot(), pin.clone()));
        Ok(view)
    }
}

impl ReadView {
    /// Read a settled merge as the target head. Both relation-based disclosure
    /// and ordinary reads must use the same candidate. Never seed AccessCache
    /// with facts about an unpublished head.
    pub fn merged_view(mut self, snapshot: crate::Snapshot) -> Self {
        self.access = None;
        self.merged = true;
        Arc::make_mut(&mut self.head).snapshot = snapshot;
        self.selected = self.head.clone();
        self
    }
}
