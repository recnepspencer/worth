use super::*;

/// The test medium's actual durable bytes, including a lost-answer publication.
#[derive(Debug, Default)]
pub(super) struct JournalContents {
    pub(super) commits: std::sync::Mutex<Vec<RelationalCanonicalCommitArtifact>>,
    pub(super) transitions: std::sync::Mutex<Vec<RelationalBranchTransitionArtifact>>,
}
impl worth_relational::facade::durability::RelationalDurableColdSource for JournalContents {
    fn retain_members(
        &self,
        members: &[worth_relational::facade::durability::RelationalDurableMemberLocator],
    ) -> Result<
        worth_relational::facade::durability::RelationalDurableMemberCustody,
        worth_relational::facade::storage::RelationalStorageUnavailableCause,
    > {
        if !members.is_empty() {
            return Err(
                worth_relational::facade::storage::RelationalStorageUnavailableCause::MissingMember,
            );
        }
        Ok(worth_relational::facade::durability::RelationalDurableMemberCustody::new(()))
    }
    fn read_member(
        &self,
        _: worth_relational::facade::durability::RelationalDurableMemberLocator,
        _: u64,
    ) -> Result<Vec<u8>, worth_relational::facade::storage::RelationalStorageUnavailableCause> {
        Err(worth_relational::facade::storage::RelationalStorageUnavailableCause::MissingMember)
    }
    fn read_commit(
        &self,
        position: worth_relational::facade::publication::PatchStreamPosition,
        limit: u64,
    ) -> Result<Vec<u8>, worth_relational::facade::storage::RelationalStorageUnavailableCause> {
        use worth_relational::facade::storage::RelationalStorageUnavailableCause as Cause;
        let commits = self.commits.lock().unwrap();
        let bytes = commits
            .iter()
            .find(|artifact| artifact.position() == position)
            .ok_or(Cause::MissingMember)?
            .as_bytes();
        if bytes.len() as u64 > limit {
            return Err(Cause::LimitExceeded {
                length: bytes.len() as u64,
                limit,
            });
        }
        Ok(bytes.to_vec())
    }
}
