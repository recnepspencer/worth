use worth_store_physical_format::store_namespace::{
    NamespaceInitializationAttempt, ProposedStoreIdentity, StableStoreIdentity,
    StagedNamespaceName, StoreNamespaceIdentityRecord, StoreNamespaceVersion,
    STORE_NAMESPACE_IDENTITY_RECORD_LENGTH,
};

use super::{
    FilesystemMediaOwner, MediaOwnerIdentity, MediaQualificationPostOwnershipCause,
    NamespaceFileOpenResult, PositionedReadRequest, PositionedReadResult, StagedNamespaceFile,
    StagedNamespaceFileOutcome, StagedNamespaceSynchronizationOutcome, StagedNamespaceWriteOutcome,
};

pub(super) struct AdmittedStoreIdentity {
    stable: StableStoreIdentity,
    existed: bool,
    owner: MediaOwnerIdentity,
    physical_root_identity: [u8; 32],
}

impl AdmittedStoreIdentity {
    pub(super) const fn stable_identity(&self) -> StableStoreIdentity {
        self.stable
    }

    pub(super) const fn existed(&self) -> bool {
        self.existed
    }

    pub(super) fn matches_physical_root(&self, observed: [u8; 32]) -> bool {
        self.physical_root_identity == observed
    }

    pub(super) fn belongs_to(&self, owner: MediaOwnerIdentity) -> bool {
        self.owner == owner
    }
}

pub(super) fn admit_store_identity(
    owner: &FilesystemMediaOwner,
    physical_root_identity: [u8; 32],
) -> Result<AdmittedStoreIdentity, MediaQualificationPostOwnershipCause> {
    match owner
        .root_directory_handle()
        .directory()
        .symlink_metadata(super::HOME_DISCARD_TOMBSTONE)
    {
        Ok(_) => return Err(MediaQualificationPostOwnershipCause::DiscardPending),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(
                MediaQualificationPostOwnershipCause::DiscardStateUnavailable {
                    kind: error.kind(),
                },
            );
        }
    }
    admit_store_identity_with_policy(owner, OrdinaryIdentityAdmission(physical_root_identity))
}

#[cfg(test)]
pub(super) fn admit_fixture_store_identity(
    owner: &FilesystemMediaOwner,
) -> Result<AdmittedStoreIdentity, MediaQualificationPostOwnershipCause> {
    let profile = super::profile_observation::observe_profile(
        owner.root_directory_handle(),
        owner.boundary(),
    )
    .expect("observe the owned fixture root");
    admit_store_identity(owner, profile.root_identity())
}

#[cfg(feature = "recovery-runtime-owner")]
pub(crate) fn admit_existing_store_identity(
    owner: &FilesystemMediaOwner,
) -> Result<AdmittedStoreIdentity, MediaQualificationPostOwnershipCause> {
    admit_store_identity_with_policy(owner, ExistingRecoveryIdentityAdmission)
}

fn admit_store_identity_with_policy<P: IdentityAdmissionPolicy>(
    owner: &FilesystemMediaOwner,
    policy: P,
) -> Result<AdmittedStoreIdentity, MediaQualificationPostOwnershipCause> {
    let path = owner.identity_record_path();
    match owner.open_existing(&path).into_result() {
        NamespaceFileOpenResult::Opened { handle, .. } => {
            let length = match handle.metadata().result() {
                super::MediaMetadataResult::Observed(metadata) => metadata.logical_length(),
                super::MediaMetadataResult::Failed(_) => return Err(identity_read(owner)),
            };
            if length != STORE_NAMESPACE_IDENTITY_RECORD_LENGTH as u64 {
                return Err(identity_read(owner));
            }
            let mut bytes = [0_u8; STORE_NAMESPACE_IDENTITY_RECORD_LENGTH];
            match handle
                .positioned_read(PositionedReadRequest::new(0, &mut bytes))
                .result()
            {
                PositionedReadResult::Transferred(transfer)
                    if transfer.bytes() == STORE_NAMESPACE_IDENTITY_RECORD_LENGTH as u64 => {}
                _ => return Err(identity_read(owner)),
            }
            let (record, physical_root_identity) =
                StoreNamespaceIdentityRecord::decode(&bytes).map_err(|_| identity_read(owner))?;
            let identity = AdmittedStoreIdentity {
                stable: record.published_identity(),
                existed: true,
                owner: owner.identity(),
                physical_root_identity,
            };
            policy.reconcile_existing(owner, &identity)?;
            Ok(identity)
        }
        NamespaceFileOpenResult::Failed(failure)
            if failure.context().io_kind() == Some(std::io::ErrorKind::NotFound) =>
        {
            policy.admit_missing(owner)
        }
        NamespaceFileOpenResult::Failed(_) => Err(identity_read(owner)),
    }
}

trait IdentityAdmissionPolicy {
    fn reconcile_existing(
        self,
        owner: &FilesystemMediaOwner,
        identity: &AdmittedStoreIdentity,
    ) -> Result<(), MediaQualificationPostOwnershipCause>;

    fn admit_missing(
        self,
        owner: &FilesystemMediaOwner,
    ) -> Result<AdmittedStoreIdentity, MediaQualificationPostOwnershipCause>;
}

#[derive(Clone, Copy)]
struct OrdinaryIdentityAdmission([u8; 32]);

impl IdentityAdmissionPolicy for OrdinaryIdentityAdmission {
    fn reconcile_existing(
        self,
        owner: &FilesystemMediaOwner,
        identity: &AdmittedStoreIdentity,
    ) -> Result<(), MediaQualificationPostOwnershipCause> {
        if !identity.matches_physical_root(self.0) {
            return Err(MediaQualificationPostOwnershipCause::RelocatedStoreRoot);
        }
        reconcile_identity_publication(owner)
    }

    fn admit_missing(
        self,
        owner: &FilesystemMediaOwner,
    ) -> Result<AdmittedStoreIdentity, MediaQualificationPostOwnershipCause> {
        publish_store_identity(owner, self.0)
    }
}

#[cfg(feature = "recovery-runtime-owner")]
#[derive(Clone, Copy)]
struct ExistingRecoveryIdentityAdmission;

#[cfg(feature = "recovery-runtime-owner")]
impl IdentityAdmissionPolicy for ExistingRecoveryIdentityAdmission {
    fn reconcile_existing(
        self,
        _owner: &FilesystemMediaOwner,
        _identity: &AdmittedStoreIdentity,
    ) -> Result<(), MediaQualificationPostOwnershipCause> {
        Ok(())
    }

    fn admit_missing(
        self,
        owner: &FilesystemMediaOwner,
    ) -> Result<AdmittedStoreIdentity, MediaQualificationPostOwnershipCause> {
        Err(identity_read(owner))
    }
}

fn reconcile_identity_publication(
    owner: &FilesystemMediaOwner,
) -> Result<(), MediaQualificationPostOwnershipCause> {
    if !matches!(
        owner.synchronize_directory_publication(owner.namespace_directory()),
        super::DirectoryPublicationSynchronizationOutcome::Synchronized(_)
    ) {
        return Err(identity_publication(owner));
    }
    if matches!(
        owner.synchronize_store_root_publication(),
        super::StoreRootPublicationSynchronizationOutcome::Failed(_)
    ) {
        return Err(identity_publication(owner));
    }
    if matches!(
        owner.synchronize_created_root_parent(),
        super::RootParentPublicationSynchronizationOutcome::Failed(_)
    ) {
        return Err(identity_publication(owner));
    }
    Ok(())
}

fn publish_store_identity(
    owner: &FilesystemMediaOwner,
    physical_root_identity: [u8; 32],
) -> Result<AdmittedStoreIdentity, MediaQualificationPostOwnershipCause> {
    let proposed = ProposedStoreIdentity::from_nonzero_bytes(random_nonzero(owner)?)
        .ok_or_else(|| identity_publication(owner))?;
    let attempt = NamespaceInitializationAttempt::from_nonzero_bytes(random_nonzero(owner)?)
        .ok_or_else(|| identity_publication(owner))?;
    let record = StoreNamespaceIdentityRecord::new(StoreNamespaceVersion::CURRENT, proposed);
    let name = StagedNamespaceName::for_identity(attempt);
    let staged = match StagedNamespaceFile::create(owner, owner.staged_identity_path(&name)) {
        StagedNamespaceFileOutcome::Created(staged) => staged,
        _ => return Err(identity_publication(owner)),
    };
    let completed = match staged.write_all(&record.encode(physical_root_identity)) {
        StagedNamespaceWriteOutcome::Completed(completed) => completed,
        _ => return Err(identity_publication(owner)),
    };
    let synchronized = match completed.synchronize() {
        StagedNamespaceSynchronizationOutcome::Synchronized(synchronized) => synchronized,
        _ => return Err(identity_publication(owner)),
    };
    let replaced = match synchronized.replace(owner.identity_publication_target()) {
        super::AtomicReplacementOutcome::Replaced(replaced) => replaced,
        _ => return Err(identity_publication(owner)),
    };
    match replaced.synchronize_publication() {
        super::DurableNamespacePublicationOutcome::Published(_) => Ok(AdmittedStoreIdentity {
            stable: record.published_identity(),
            existed: false,
            owner: owner.identity(),
            physical_root_identity,
        }),
        _ => Err(identity_publication(owner)),
    }
}

fn random_nonzero(
    owner: &FilesystemMediaOwner,
) -> Result<[u8; 16], MediaQualificationPostOwnershipCause> {
    loop {
        let mut bytes = [0_u8; 16];
        getrandom::fill(&mut bytes).map_err(|_| identity_publication(owner))?;
        if bytes != [0; 16] {
            return Ok(bytes);
        }
    }
}

fn identity_read(_: &FilesystemMediaOwner) -> MediaQualificationPostOwnershipCause {
    MediaQualificationPostOwnershipCause::IdentityRead
}

fn identity_publication(_: &FilesystemMediaOwner) -> MediaQualificationPostOwnershipCause {
    MediaQualificationPostOwnershipCause::IdentityPublication
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filesystem_media::{FilesystemMediaAdmissionAuthority, HOME_DISCARD_TOMBSTONE};

    #[test]
    fn a_discard_intent_seen_after_namespace_admission_fences_identity_publication() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let owner =
            FilesystemMediaOwner::admit(root, FilesystemMediaAdmissionAuthority::for_test())
                .unwrap();
        // Model the namespace contents seen under the lease if a discard
        // interrupted an opener between its namespace scan and lease acquisition.
        let tombstone = root.join(HOME_DISCARD_TOMBSTONE);
        std::fs::write(&tombstone, b"interrupted discard").unwrap();
        let profile = super::super::profile_observation::observe_profile(
            owner.root_directory_handle(),
            owner.boundary(),
        )
        .unwrap();
        assert!(matches!(
            admit_store_identity(&owner, profile.root_identity()),
            Err(MediaQualificationPostOwnershipCause::DiscardPending)
        ));
        assert!(!root.join("namespace/identity").exists());
        assert_eq!(std::fs::read(tombstone).unwrap(), b"interrupted discard");
    }
}
