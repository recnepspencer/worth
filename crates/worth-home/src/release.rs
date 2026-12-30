//! Compute outside the publication lock, then fence every answer or error.
use super::{CommitPreview, Home, ReadView};
use crate::Error;
use std::{sync::atomic::Ordering, sync::Arc};
use worth_id::BranchId;
use worth_relational::DbRoot;
use worth_value::Timestamp;

/// What an answer's release is judged by: the views it was disclosed through.
#[derive(Clone, Copy)]
pub enum ReleaseFence<'a> {
    /// Released while each view's audience may still be told what it was disclosed: the reached
    /// lanes compared at each original instant, then the clock sampled once after the last
    /// lookup. A window crossing invalidates even unchanged rows.
    Views(&'a [&'a ReadView]),
    /// Observed reads together with cached answers, which require
    /// exact posture because their per-row evidence is not persisted.
    Memo {
        observed: &'a [&'a ReadView],
        cached: &'a [&'a ReadView],
    },
    /// A whole-program read also depends on scopes declared by grants
    /// to subjects outside the reader's own authority lanes.
    DisclosureScopes(&'a ReadView),
    /// Whole-branch decisions require the exact posture, scope inventory and generation.
    Review(&'a [&'a ReadView]),
    /// A head-dependent aggregate: additionally the exact movement
    /// generation checked during computation, even across an ABA rewind.
    Head(&'a ReadView),
    /// A history or home-row answer that also depends on `branch` in the
    /// very same snapshot: both audiences compared at a single handoff.
    Across(&'a ReadView, BranchId),
    /// Settled drafts supply their own disclosure root. Cached answers
    /// also require exact posture. Movement previews fence their inputs.
    Settled(&'a CommitPreview, &'a [&'a ReadView], &'a [&'a ReadView]),
}
fn scoped_root(views: &[&ReadView], root: &Arc<DbRoot>) -> Result<Option<Arc<DbRoot>>, Error> {
    for view in views {
        if !view.same_disclosure_scopes(root)? {
            return Ok(None);
        }
    }
    Ok(Some(root.clone()))
}

impl Home {
    pub(super) fn check_health(&self) -> Result<(), Error> {
        if self.shared.poisoned.load(Ordering::Acquire) || self.shared.writer.is_poisoned() {
            return Err(Error::Poisoned);
        }
        Ok(())
    }
    /// Whether `view` may answer anew under an unchanged posture: see
    /// [`ReadView::fenced_by`].
    pub fn fences(&self, view: &ReadView) -> Result<bool, Error> {
        view.fenced_by(&*self.root()?)
    }
    /// Release success and refusal only after checking every view and deadline.
    pub fn release_after<T, E: From<Error>>(
        &self,
        fence: ReleaseFence<'_>,
        deadline: Option<Timestamp>,
        compute: impl FnOnce() -> Result<T, E>,
    ) -> Result<T, E> {
        let answer = compute();
        let ok = match fence {
            ReleaseFence::Memo { observed, cached } => {
                self.release(observed, cached, deadline, false)
            }
            ReleaseFence::Views(views) => self.release(views, &[], deadline, false),
            ReleaseFence::DisclosureScopes(view) => {
                self.release_on(&[view], &[], deadline, false, |root| {
                    scoped_root(&[view], root)
                })
            }
            ReleaseFence::Review(views) => {
                self.release_on(&[], views, deadline, true, |root| scoped_root(views, root))
            }
            ReleaseFence::Head(view) => self.release(&[view], &[], deadline, true),
            ReleaseFence::Across(view, branch) if branch == view.branch() => {
                self.release(&[view], &[], deadline, false)
            }
            ReleaseFence::Across(view, branch) => view
                .answer_on(branch)
                .and_then(|other| self.release(&[view, &other], &[], deadline, false)),
            ReleaseFence::Settled(preview, seen, memo) => preview.releases(seen, memo, deadline),
        }?;
        ok.then_some(answer).ok_or(Error::ReleaseUnavailable)?
    }
    pub(super) fn release(
        &self,
        views: &[&ReadView],
        cached: &[&ReadView],
        until: Option<Timestamp>,
        same_head: bool,
    ) -> Result<bool, Error> {
        self.release_on(views, cached, until, same_head, |root| {
            Ok(Some(root.clone()))
        })
    }
    /// Releases `views` as judged on the root `basis` derives from each published root it is
    /// handed: the published root itself, or what an unpublished commit would make of it
    /// (`None`: nothing to judge on, so nothing is released).
    pub(super) fn release_on(
        &self,
        views: &[&ReadView],
        cached: &[&ReadView],
        mut until: Option<Timestamp>,
        same_head: bool,
        basis: impl Fn(&Arc<DbRoot>) -> Result<Option<Arc<DbRoot>>, Error>,
    ) -> Result<bool, Error> {
        let now = self.judge_release(until.is_some(), |authority, root| {
            let Some(snapshot) = basis(root)? else {
                return Ok(false);
            };
            authority.matches(&snapshot, views, cached, &mut until, same_head)
        })?;
        Ok(now.is_some_and(|now| until.is_none_or(|end| now < end)))
    }
    /// Check the pinned root and any replacement against one clock sample.
    fn judge_release(
        &self,
        timed: bool,
        mut judge: impl FnMut(&Self, &Arc<DbRoot>) -> Result<bool, Error>,
    ) -> Result<Option<Timestamp>, Error> {
        self.check_health()?;
        let root = self.root()?;
        // The clock can allow publication to progress. Hold no lock across it.
        if !judge(self, &root)? {
            return Ok(None);
        }
        let sample = self.shared.clock.sample()?;
        let now = if timed {
            sample.publication()?
        } else {
            sample.timestamp()
        };
        // The directory writer publishes independently of this process.
        // Judge the same views on its latest durable root, including any
        // revocations or later clock latch, without moving the pinned data.
        let refresh = self.snapshot_authority()?;
        let authority = refresh.as_ref().unwrap_or(self);
        let latest = authority.root()?;
        self.check_health()?;
        if !Arc::ptr_eq(&root, &latest) && !judge(authority, &latest)? {
            return Ok(None);
        }
        let now = match refresh {
            Some(latest) => now.max(Timestamp::from_unix_micros(latest.shared.clock.latest())),
            None => now,
        };
        Ok(Some(now))
    }
    fn matches(
        &self,
        root: &Arc<DbRoot>,
        views: &[&ReadView],
        cached: &[&ReadView],
        until: &mut Option<Timestamp>,
        same_head: bool,
    ) -> Result<bool, Error> {
        let observed = views.iter().map(|view| (view, false));
        for (view, exact) in observed.chain(cached.iter().map(|view| (view, true))) {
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
            if !view.observes_root(root) {
                let stands = if view.posture()? == current {
                    view.witnesses_still_disclosed(root)?
                } else {
                    !exact && view.still_disclosed(root)?
                };
                if !stands {
                    return Ok(false);
                }
            }
            *until = (*until).into_iter().chain(end).min();
        }
        Ok(true)
    }
}

impl crate::Home {
    /// The directory has no entry requirement of its own. Check each
    /// named branch on the same snapshot. Withhold names individually if
    /// the directory writer has since withdrawn access.
    pub fn visible_branches(
        &self,
        reader: worth_relational::Reader,
        prefix: &str,
    ) -> Result<Vec<(String, BranchId)>, Error> {
        let viewer = self.pin_view(worth_relational::MAIN, reader, None)?;
        let (catalog, _) = crate::HomeRecords::inspection_catalog(&viewer)?;
        let mut names = Vec::new();
        for (name, branch) in catalog {
            if name.starts_with(prefix) {
                let named = viewer.answer_on(branch)?;
                names.push((name, named, true, None));
            }
        }
        let now = self
            .judge_release(false, |authority, root| {
                for (_, named, visible, until) in &mut names {
                    *visible = *visible && authority.matches(root, &[named], &[], until, false)?;
                }
                Ok(true)
            })?
            .ok_or(Error::ReleaseUnavailable)?;
        Ok(names
            .into_iter()
            .filter(|(_, _, visible, until)| *visible && until.is_none_or(|end| now < end))
            .map(|(name, named, _, _)| (name, named.branch()))
            .collect())
    }
}
