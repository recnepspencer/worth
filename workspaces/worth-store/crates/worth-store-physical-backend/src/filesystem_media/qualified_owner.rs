use std::ops::Deref;
use std::sync::{RwLock, RwLockReadGuard};

use super::FilesystemMediaOwner;

/// A backend operation borrows the qualified OS owner for its media route.
pub(super) struct QualifiedOwnerGuard<'a>(RwLockReadGuard<'a, Option<FilesystemMediaOwner>>);

impl<'a> QualifiedOwnerGuard<'a> {
    pub(super) fn try_acquire(owner: &'a RwLock<Option<FilesystemMediaOwner>>) -> Option<Self> {
        let guard = owner
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.is_some().then_some(Self(guard))
    }
}

impl Deref for QualifiedOwnerGuard<'_> {
    type Target = FilesystemMediaOwner;

    fn deref(&self) -> &Self::Target {
        self.0
            .as_ref()
            .expect("the read guard retains the qualified owner")
    }
}

/// Idle artifact-tree views retain only the qualified boundary. Borrow the
/// filesystem owner at the operation that uses it, so the view stays Send
/// and holding it does not delay close.
#[derive(Clone, Copy)]
pub(super) enum ArtifactMediaAccess<'media> {
    Qualified(&'media super::QualifiedFilesystemMedia),
    #[cfg(feature = "recovery-runtime-owner")]
    Recovery(&'media FilesystemMediaOwner),
}

impl ArtifactMediaAccess<'_> {
    pub(super) fn borrow(&self) -> Result<ArtifactMediaOwner<'_>, super::ArtifactTreeFailure> {
        match self {
            Self::Qualified(media) => media
                .artifact_tree_owner()
                .map(ArtifactMediaOwner::Qualified)
                .ok_or_else(|| {
                    super::ArtifactTreeFailure::structural(
                        super::ArtifactTreeFailureKind::DeniedBeforeEffect,
                    )
                }),
            #[cfg(feature = "recovery-runtime-owner")]
            Self::Recovery(owner) => Ok(ArtifactMediaOwner::Recovery(owner)),
        }
    }
}

pub(super) enum ArtifactMediaOwner<'media> {
    Qualified(QualifiedOwnerGuard<'media>),
    #[cfg(feature = "recovery-runtime-owner")]
    Recovery(&'media FilesystemMediaOwner),
}

impl Deref for ArtifactMediaOwner<'_> {
    type Target = FilesystemMediaOwner;

    fn deref(&self) -> &Self::Target {
        match self {
            Self::Qualified(owner) => owner,
            #[cfg(feature = "recovery-runtime-owner")]
            Self::Recovery(owner) => owner,
        }
    }
}
