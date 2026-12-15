//! Synchronous handoff needs only the published snapshot. No interest is
//! registered, and user code never runs under the publication lock.
use super::{Home, ReadView};
use crate::Error;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use worth_relational::DbRoot;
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
        until: Option<Timestamp>,
        same_head: bool,
    ) -> Result<bool, Error> {
        self.release_on(views, until, same_head, |root| Ok(Some(root.clone())))
    }

    /// Releases `views` as judged on the root `basis` derives from each
    /// published root it is handed: the published root itself, or what an
    /// unpublished commit would make of it (`None`: nothing to judge on,
    /// so nothing is released).
    pub(super) fn release_on(
        &self,
        views: &[&ReadView],
        mut until: Option<Timestamp>,
        same_head: bool,
        basis: impl Fn(&Arc<DbRoot>) -> Result<Option<Arc<DbRoot>>, Error>,
    ) -> Result<bool, Error> {
        self.check_health()?;
        let root = self.root()?;
        // A clock adapter can itself allow publication to progress. Never
        // hold the published lock across it. If a writer won the race,
        // compare only the reached lanes again on the replacement root.
        let Some(first) = basis(&root)? else {
            return Ok(false);
        };
        if !self.matches(&first, views, &mut until, same_head)? {
            return Ok(false);
        }
        let now = self.shared.clock.sample()?.timestamp();
        let latest = self.root()?;
        self.check_health()?;
        if !Arc::ptr_eq(&root, &latest) {
            let Some(again) = basis(&latest)? else {
                return Ok(false);
            };
            if !self.matches(&again, views, &mut until, same_head)? {
                return Ok(false);
            }
        }
        Ok(until.is_none_or(|end| now < end))
    }

    fn matches(
        &self,
        root: &Arc<DbRoot>,
        views: &[&ReadView],
        until: &mut Option<Timestamp>,
        same_head: bool,
    ) -> Result<bool, Error> {
        for view in views {
            let head = match root.head(view.branch()) {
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
            if !view.observes_root(root)
                && view.posture()? != current
                && !view.still_disclosed(root)?
            {
                return Ok(false);
            }
            *until = (*until).into_iter().chain(end).min();
        }
        Ok(true)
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
        let other = view.answer_on(branch)?;
        self.can_release(&[view, &other], None)
    }
}
