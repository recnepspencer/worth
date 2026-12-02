//! Attaching and refreshing: the S8 gate runs before any view is captured.
use std::sync::Arc;

use worth_query_host::{Home, InstallableProgram, Session};

use super::live::Wake;
use super::{DevToolsState, Live, PrincipalKey, Selection};
use crate::capture::{self, Waterfall};

impl DevToolsState {
    /// Subscribes to `home`'s commits; `on_wake` runs on each commit,
    /// transaction or branch-catalog change, from any thread. Everything
    /// captured from a previous Home is forgotten; the open tab, the dock
    /// side and the transaction filter stay.
    pub fn attach<P: InstallableProgram>(
        &mut self,
        home: &Home<P>,
        on_wake: impl Fn() + Send + Sync + 'static,
    ) {
        self.attach_waking(home, Arc::new(on_wake));
    }

    /// Drops every subscription and everything captured from the Home.
    pub fn detach(&mut self) {
        self.live = None;
        self.forget_home();
    }

    pub(crate) fn attach_waking<P: InstallableProgram>(&mut self, home: &Home<P>, wake: Wake) {
        self.detach();
        self.live = Some(Live::attach(home, wake));
    }

    /// Recaptures every view as `session`'s principal may see it. A new
    /// principal first loses everything captured for the previous one; one
    /// without whole-product read authority loses the branch catalog, its
    /// picks, the Transaction Waterfall and the tap and catalog watch. A
    /// replaced or reopened Home is re-attached first, keeping the wake.
    pub fn refresh<P: InstallableProgram>(&mut self, home: &Home<P>, session: &Session<'_, P>) {
        if !self.is_attached_to(home) {
            let wake = self.live.as_ref().map(Live::wake);
            self.attach_waking(home, wake.unwrap_or_else(|| Arc::new(|| {})));
        }
        self.stale = false;
        self.gate_principal(session);
        self.gate_branch(session);
        let capabilities = session.branches().capabilities();
        let whole_product = capabilities.as_ref().is_ok_and(|caps| caps.can_read_branches());
        if !whole_product {
            self.selection.forget_branches();
            self.waterfall.withhold();
        }
        let mut errors = Vec::new();
        if let Some(live) = self.live.as_mut() {
            live.take_dirty();
            live.gate(home, session, whole_product);
            if let Some(tap) = live.tap() {
                self.waterfall.drain(tap);
            }
            errors.append(&mut live.errors);
        }
        let mut captured =
            capture::capture(home, session, &mut self.selection, capabilities, &self.waterfall);
        captured.errors.append(&mut errors);
        self.captured = Some(captured);
    }

    /// Forgets every view, pick and transaction of the previous Home.
    fn forget_home(&mut self) {
        self.captured = None;
        self.principal = None;
        self.branch = None;
        self.waterfall = Waterfall::default();
        let selection = &mut self.selection;
        selection.data_filter.clear();
        selection.cursors.clear();
        selection.focus = None;
        selection.forget_branches();
        selection.schema_subtab = super::SchemaSubTab::Fields;
        self.stale = true;
    }

    /// Forgets every view, pick and transaction when the principal changed.
    /// Picks made before the first capture came from no principal and stay.
    fn gate_principal<P: InstallableProgram>(&mut self, session: &Session<'_, P>) {
        let key = PrincipalKey::of(session);
        if self.principal.as_ref() == Some(&key) {
            return;
        }
        if self.principal.replace(key).is_some() {
            self.selection = Selection { filter: self.selection.filter, ..Selection::default() };
        }
        self.branch = Some(session.branch());
        self.captured = None;
        self.waterfall.withhold();
        if let Some(live) = self.live.as_mut() {
            live.close_gated();
        }
    }

    /// Forgets the Data picks of the previous branch when the same
    /// principal switched branch. The waterfall, the tap and the catalog
    /// watch span the whole Home, so they stay.
    fn gate_branch<P: InstallableProgram>(&mut self, session: &Session<'_, P>) {
        let branch = session.branch();
        if self.branch == Some(branch) {
            return;
        }
        self.branch = Some(branch);
        self.selection.data_filter.clear();
        self.selection.cursors.clear();
        self.selection.focus = None;
        self.selection.time_travel = None;
    }
}
