use super::{Home, Receipt};
use worth_authz::{Audience, BranchAuthorization, WriteRequest};
use worth_id::{BranchId, CommitId, EntityId};
use worth_relational::{
    admit, branch_slot, tag_key, tagged, visible_tag, DbRoot, Error, Facts, LoggedWrite, Reader,
    RootDelta, TagFrontierOp, TagRow,
};

impl Home {
    pub fn tag(&self, tag: EntityId) -> Result<Option<CommitId>, Error> {
        tagged(&*self.root()?, tag)
    }

    /// Points `tag` at `commit` if it currently points at `expected`.
    pub fn tag_frontier_expected(
        &self,
        tag: EntityId,
        expected: Option<CommitId>,
        commit: CommitId,
    ) -> Result<Receipt, Error> {
        self.change_tag(tag, expected, Some(commit), None)
    }

    /// Changes one branch-local tag under the same fence that checks
    /// entry, direct-write authority and history membership.
    pub fn change_branch_tag(
        &self,
        branch: BranchId,
        reader: Reader,
        slot: u32,
        expected: Option<CommitId>,
        target: Option<CommitId>,
    ) -> Result<Receipt, Error> {
        self.change_tag(
            branch_slot(branch, slot),
            expected,
            target,
            Some((branch, reader)),
        )
    }

    fn change_tag(
        &self,
        tag: EntityId,
        expected: Option<CommitId>,
        target: Option<CommitId>,
        by: Option<(BranchId, Reader)>,
    ) -> Result<Receipt, Error> {
        let pass = admit::<TagFrontierOp>(&self.shared.admission)?;
        self.moved(&pass, &[], |root, limits| {
            let current = if let Some((branch, reader)) = by {
                self.admit_tag(
                    root,
                    branch,
                    reader,
                    worth_relational::RefOrigin::BranchHead,
                    limits,
                )?;
                if let Some(id) = target {
                    root.branch_commit(branch, id)?;
                }
                visible_tag(root, branch, tag)?
            } else {
                if let Some(id) = target {
                    root.commit(id)?;
                }
                tagged(root, tag)?
            };
            let row = tag_write(tag, current, expected, target)?;
            Ok(RootDelta::transaction(Vec::new(), vec![row]))
        })
    }

    pub(super) fn admit_tag(
        &self,
        root: &DbRoot,
        branch: BranchId,
        reader: Reader,
        origin: worth_relational::RefOrigin,
        limits: &mut worth_relational::Validity,
    ) -> Result<(), Error> {
        let head = root.head(branch)?;
        let facts = Facts::new(&root.home_rows, &head.snapshot.rows);
        let auth = BranchAuthorization::all_from(self.shared.schema.policy().clone());
        let now = self.now()?;
        let actor = Audience::new(reader.principal(), branch, now);
        limits.grant(root, actor)?;
        // Only the merge itself can produce a landed commit. It already
        // passed merge protection and quorum. Still demand the tag writer's
        // Commit grant. Every other tag is a direct write.
        let protection = match origin {
            worth_relational::RefOrigin::LandedCommit => worth_authz::BranchProtection::open(),
            worth_relational::RefOrigin::BranchHead => {
                self.shared.schema.enforced(root.protection(branch)?)
            }
        };
        let write = WriteRequest::new(actor, protection, &[]);
        let admitted = auth
            .authorize_source_read(&facts, reader.on(branch, now), &[])
            .and_then(|()| auth.authorize_write(&facts, &write));
        facts.settle()?;
        admitted?;
        Ok(())
    }
}

pub(super) fn tag_write(
    tag: EntityId,
    current: Option<CommitId>,
    expected: Option<CommitId>,
    target: Option<CommitId>,
) -> Result<LoggedWrite, Error> {
    if current != expected || (expected.is_none() && target.is_none()) {
        return Err(Error::TagMoved);
    }
    let after = target.map(|commit| TagRow { commit }.cell());
    Ok(LoggedWrite::authored(tag_key(tag), after))
}
