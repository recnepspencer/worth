use crate::facade::{
    SecretCustodyDenial, SecretHomeOpenDenial, SecretRevealDenial, SecretRotationDenial,
};

use super::summary::{
    WorthQueryRefusalCategory as Category, WorthQueryRefusalSummary as Summary,
    WorthQueryUserFacingRefusal,
};

impl WorthQueryUserFacingRefusal for SecretCustodyDenial {
    fn user_summary(&self) -> Summary {
        match self {
            Self::KmsUnavailable(_) => Summary::with_message(
                Category::Unavailable,
                "The key needed for this secret is unavailable.",
            ),
            Self::RandomnessUnavailable => Summary::of(Category::Unavailable),
            Self::SecretEnvelopeTampered => Summary::with_message(
                Category::Storage,
                "The app could not verify this stored secret.",
            ),
            Self::InvalidSecretValue => Summary::of(Category::Storage),
            Self::Capacity => Summary::of(Category::Capacity),
        }
    }
}

impl WorthQueryUserFacingRefusal for SecretHomeOpenDenial {
    fn user_summary(&self) -> Summary {
        let category = match self {
            Self::MissingKmsProvider => Category::Unsupported,
            Self::EntropyUnavailable => Category::Unavailable,
        };
        Summary::with_message(category, self.summary())
    }
}

impl WorthQueryUserFacingRefusal for SecretRevealDenial {
    fn user_summary(&self) -> Summary {
        match self {
            Self::AccessDenied => Summary::of(Category::PermissionDenied),
            Self::Authorization(cause) => cause.user_summary(),
            Self::ReadUnavailable => Summary::of(Category::NotFound),
            Self::Execution(cause) => cause.user_summary(),
            Self::Custody(cause) => cause.user_summary(),
        }
    }
}

impl WorthQueryUserFacingRefusal for SecretRotationDenial {
    fn user_summary(&self) -> Summary {
        match self {
            Self::AccessDenied | Self::Authorization(_) => Summary::of(Category::PermissionDenied),
            Self::RotationAuthorizationMissing => Summary::with_message(
                Category::Unsupported,
                "Declare InstallableProgram::secret_rotation_authorization before rotating secret keys.",
            ),
            Self::Execution(cause) => cause.user_summary(),
            Self::Custody(cause) => cause.user_summary(),
            Self::TargetVersionInactive => Summary::with_message(
                Category::Validation,
                "Activate the target key version before rotating the stored secrets.",
            ),
            Self::ReadUnavailable => Summary::of(Category::Storage),
            Self::WorkLimit => Summary::of(Category::Capacity),
            Self::CommitRejected => Summary::of(Category::Conflict),
            Self::Publication(cause) => cause.user_summary(),
        }
    }
}
