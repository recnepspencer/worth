use super::{
    Ability, Arc, BranchHead, BranchId, EntityId, Error, ExpectedSharingToken, GrantTarget, Mutex,
    PurposeId, Reader, SessionCore, Standing, Weak,
};

impl SessionCore {
    pub(super) fn part(&self) -> Self {
        let standing = self
            .standing
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Self {
            core: self.core.clone(),
            hold: self.hold.clone(),
            actor: self.actor,
            standing: Arc::new(Mutex::new(standing.duplicate())),
            moves: std::sync::OnceLock::new(),
            watches: Arc::default(),
        }
    }

    pub(super) fn set_purpose(&mut self, purpose: Option<PurposeId>) {
        self.actor = self.actor.for_purpose(purpose);
        self.standing
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .purpose = purpose;
    }

    pub(crate) fn require_branch(&self, branch: BranchId, ability: Ability) -> Result<(), Error> {
        self.core.require_open()?;
        self.core.require(branch, self.reader(), ability)
    }
    pub(super) fn pin(&self) -> Result<crate::read::PinnedCore, Error> {
        crate::read::PinnedCore::head(&self.core, self.current_branch()?, self.reader())
    }

    pub(crate) fn principal(&self) -> EntityId {
        self.actor.principal()
    }

    pub(crate) fn purpose(&self) -> Option<PurposeId> {
        self.actor.purpose()
    }

    pub(crate) fn reader(&self) -> Reader {
        self.actor
    }

    pub(super) fn program(&self) -> &worth_query_decl::ProgramDecl {
        &self.core.program
    }

    pub(crate) fn current_branch(&self) -> Result<BranchId, Error> {
        Ok(self.standing.lock()?.branch())
    }

    pub(crate) fn readable(&self, branch: BranchId) -> Result<bool, Error> {
        Ok(self.core.try_open_view(branch, self.actor, None)?.is_some())
    }

    pub(crate) fn standing(&self) -> Weak<Mutex<Standing>> {
        Arc::downgrade(&self.standing)
    }

    pub(super) fn branch_moves(&self) -> worth_signal::DeliveryCursor<BranchId> {
        self.moves
            .get_or_init(|| worth_signal::SharedWindow::new(std::num::NonZeroUsize::MIN))
            .cursor()
    }

    pub(crate) fn follows(&self, moves: &worth_signal::DeliveryCursor<BranchId>) -> bool {
        self.moves.get().is_some_and(|window| window.owns(moves))
    }

    pub(crate) fn settle(&self, target: Standing) -> Result<(), Error> {
        self.settle_from(target, None)
    }

    pub(super) fn settle_from(
        &self,
        target: Standing,
        from: Option<BranchId>,
    ) -> Result<(), Error> {
        let branch = target.branch();
        let mut standing = self.standing.lock()?;
        if let Some(expected) = from
            && standing.branch() != expected
        {
            return Err(worth_query_runtime::error_from_inner(
                worth_query_runtime::ErrorInner::HeadMoved {
                    branch: expected,
                    heads: None,
                },
            ));
        }
        if standing.branch() == branch {
            return Ok(());
        }
        *standing = target;
        standing.purpose = self.purpose();
        let wakes = self.moves.get().map(|window| window.publish(branch));
        drop(standing);
        if let Some(wakes) = wakes {
            wakes.notify();
        }
        Ok(())
    }

    pub(super) fn head_token(&self) -> Result<BranchHead, Error> {
        self.core.require_open()?;
        let head = self
            .core
            .open_view(self.current_branch()?, self.reader(), None)?;
        let (token, _) = self
            .core
            .release_through(&head.view, || head.view.branch_head())?;
        Ok(token)
    }

    pub(super) fn expected_sharing(&self) -> Result<ExpectedSharingToken, Error> {
        self.core.require_open()?;
        let head = self
            .core
            .open_view(self.current_branch()?, self.reader(), None)?;
        self.core
            .release_through(&head.view, || head.view.branch_sharing())
    }

    pub(super) fn has_unrestricted_read_disclosure(&self) -> Result<bool, Error> {
        self.core.require_open()?;
        crate::read::PinnedCore::unrestricted_read(
            &self.core,
            self.current_branch()?,
            self.reader(),
        )
    }

    pub(super) fn can(&self, ability: Ability, target: GrantTarget) -> Result<bool, Error> {
        self.core
            .may(self.reader(), || self.current_branch(), ability, target)
    }
}
