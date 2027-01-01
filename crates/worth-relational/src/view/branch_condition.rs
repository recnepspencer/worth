//! What a caller saw of a branch, held to the root a later operation on the
//! whole branch publishes onto: its head, and who it was shared with. A
//! grant is a home row and moves no head, so the head alone cannot say that
//! nobody was given the branch meanwhile.

use std::fmt;

use worth_authz::{Ability, GrantTarget};
use worth_id::{BranchId, HomeId};

use super::ReadView;
use crate::commit::DbRoot;
use crate::constraints::grants_range;
use crate::git::BranchHead;
use crate::rows::RangeStamp;
use crate::Error;

/// The grants a branch itself carried when a caller looked, bound to the
/// home that issued it. Opaque: it neither prints nor compares, so holding
/// one tells nothing of grants its holder may not list.
#[derive(Clone, Copy)]
pub struct ExpectedSharingToken {
    home: HomeId,
    branch: BranchId,
    grants: RangeStamp,
}

impl fmt::Debug for ExpectedSharingToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ExpectedSharingToken")
            .field("branch", &self.branch)
            .finish_non_exhaustive()
    }
}

impl ExpectedSharingToken {
    fn of(root: &DbRoot, branch: BranchId) -> Result<Self, Error> {
        let range = grants_range(GrantTarget::Branch(branch));
        Ok(Self {
            home: root.home,
            branch,
            grants: root.home_rows.range_stamp(&range)?,
        })
    }
}

impl ReadView {
    /// The token expecting the grants this view's branch carries now.
    pub fn branch_sharing(&self) -> Result<ExpectedSharingToken, Error> {
        self.require_on_branch(Ability::Enter)?;
        ExpectedSharingToken::of(&self.root, self.branch)
    }
}

/// Refuses unless `branch`, as `root` holds it, is still at `head` and still
/// carries exactly the grants `sharing` saw. A protection change moves the
/// movement generation, so `head` answers for it.
pub fn require_branch_unmoved(
    root: &DbRoot,
    branch: BranchId,
    (head, sharing): (&BranchHead, &ExpectedSharingToken),
) -> Result<(), Error> {
    if root.reference(branch)?.token(root.home) != *head {
        return Err(Error::HeadMoved {
            branch,
            heads: None,
        });
    }
    let now = ExpectedSharingToken::of(root, branch)?;
    if (now.home, now.branch, now.grants) != (sharing.home, sharing.branch, sharing.grants) {
        return Err(Error::SharingMoved { branch });
    }
    Ok(())
}
