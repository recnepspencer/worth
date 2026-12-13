//! Synchronous handoff needs only the published snapshot. No interest is
//! registered, and user code never runs under the publication lock.
use super::{Home, ReadView};
use crate::Error;
use std::sync::atomic::Ordering;
use worth_value::Timestamp;

impl Home {
    pub(super) fn check_health(&self) -> Result<(), Error> {
        if self.shared.poisoned.load(Ordering::Acquire) || self.shared.writer.is_poisoned() {
            return Err(Error::Poisoned);
        }
        Ok(())
    }

    /// Compare the reached lanes at each original instant, then sample once
    /// after the last lookup. A window crossing invalidates even unchanged rows.
    pub fn can_release(
        &self,
        views: &[&ReadView],
        until: Option<Timestamp>,
    ) -> Result<bool, Error> {
        self.release(views, until, false)
    }

    /// A head-dependent aggregate additionally requires the exact movement
    /// generation checked during computation, even across an ABA rewind.
    pub fn can_release_head(&self, view: &ReadView) -> Result<bool, Error> {
        self.release(&[view], None, true)
    }

    fn release(
        &self,
        views: &[&ReadView],
        mut until: Option<Timestamp>,
        same_head: bool,
    ) -> Result<bool, Error> {
        self.check_health()?;
        let root = self.root()?;
        // A clock adapter can itself allow publication to progress. Never
        // hold the published lock across it. If a writer won the race,
        // compare only the reached lanes again on the replacement root.
        if !self.matches(&root, views, &mut until, same_head)? {
            return Ok(false);
        }
        let now = self.shared.clock.sample()?.timestamp();
        let latest = self.root()?;
        self.check_health()?;
        if !std::sync::Arc::ptr_eq(&root, &latest)
            && !self.matches(&latest, views, &mut until, same_head)?
        {
            return Ok(false);
        }
        Ok(until.is_none_or(|end| now < end))
    }

    fn matches(
        &self,
        root: &std::sync::Arc<crate::commit::DbRoot>,
        views: &[&ReadView],
        until: &mut Option<Timestamp>,
        same_head: bool,
    ) -> Result<bool, Error> {
        for view in views {
            let head = match root.head(view.branch) {
                Ok(head) => head,
                Err(Error::UnknownBranch(_)) => return Ok(false),
                Err(error) => return Err(error),
            };
            if same_head && !view.same_movement(root)? {
                return Ok(false);
            }
            let (current, end) = self.shared.access.posture_window(
                root,
                self.shared.schema.policy(),
                view.audience(),
                &head,
            )?;
            if !std::sync::Arc::ptr_eq(root, &view.root) && view.posture()? != current {
                return Ok(false);
            }
            *until = (*until).into_iter().chain(end).min();
        }
        Ok(true)
    }
}

impl ReadView {
    /// The publication epoch of the installed edit (including any lawful
    /// rebase) must still stand. Compare home lanes and grant windows
    /// independently, with the relation epoch held fixed.
    pub fn follows_edit(
        &self,
        before: &Self,
        installed: worth_id::CommitId,
    ) -> Result<bool, Error> {
        Ok(self.commit() == before.commit()
            && self.root.commit(installed)?.relation_epoch == self.head.relation_epoch
            && before.posture()?
                == crate::view::posture_of(
                    &self.root,
                    self.schema.policy(),
                    self.audience(),
                    &before.head,
                )?)
    }
}

impl Home {
    /// A history or Home-row answer can depend on another branch in the
    /// very same snapshot. Compare both audiences at a single handoff.
    pub fn can_release_across(
        &self,
        view: &ReadView,
        branch: worth_id::BranchId,
    ) -> Result<bool, Error> {
        if branch == view.branch() {
            return self.can_release(&[view], None);
        }
        let other = ReadView::at(
            view.schema.clone(),
            view.root.clone(),
            view.audience().on_branch(branch),
            None,
        )?;
        self.can_release(&[view, &other], None)
    }
}
