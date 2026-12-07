use std::ops::Deref;
use std::sync::{RwLock, RwLockReadGuard};

use super::FilesystemMediaOwner;

/// A backend operation borrows the qualified OS owner for its media route.
pub(super) struct QualifiedOwnerGuard<'a>(RwLockReadGuard<'a, Option<FilesystemMediaOwner>>);

impl<'a> QualifiedOwnerGuard<'a> {
    pub(super) fn acquire(owner: &'a RwLock<Option<FilesystemMediaOwner>>) -> Self {
        let guard = owner
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert!(
            guard.is_some(),
            "media access requires a live qualified owner"
        );
        Self(guard)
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
    pub(super) fn borrow(&self) -> ArtifactMediaOwner<'_> {
        match self {
            Self::Qualified(media) => ArtifactMediaOwner::Qualified(media.artifact_tree_owner()),
            #[cfg(feature = "recovery-runtime-owner")]
            Self::Recovery(owner) => ArtifactMediaOwner::Recovery(owner),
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
