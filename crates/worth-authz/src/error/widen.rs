//! Carrying a store-free refusal into a call that can also fail in a store.

use super::Error;

impl Error {
    /// The same refusal, typed for a call whose store fails with `E`. A
    /// store-free error holds no store failure, so nothing is lost.
    pub(crate) fn widen<E>(self) -> Error<E> {
        match self {
            Self::TraversalBudgetExceeded { budget } => Error::TraversalBudgetExceeded { budget },
            Self::UnknownEdge { from, to } => Error::UnknownEdge { from, to },
            Self::EdgeOverflow { from, to } => Error::EdgeOverflow { from, to },
            Self::AudienceMismatch { selected, head } => Error::AudienceMismatch { selected, head },
            Self::FieldCountMismatch { expected, found } => {
                Error::FieldCountMismatch { expected, found }
            }
            Self::UnsealedSecretField { field } => Error::UnsealedSecretField { field },
            Self::SecretOutsideSecretField { field } => Error::SecretOutsideSecretField { field },
            Self::SecretFieldNotIndexable => Error::SecretFieldNotIndexable,
            Self::FilterNotBoolean => Error::FilterNotBoolean,
            Self::FilterOperandUnbound { operand } => Error::FilterOperandUnbound { operand },
            Self::FilterOperandKind { operand, kind } => Error::FilterOperandKind { operand, kind },
            Self::Expression(inner) => Error::Expression(inner),
            Self::NotSummable { field, kind } => Error::NotSummable { field, kind },
            Self::AggregateOverflow { field } => Error::AggregateOverflow { field },
            Self::CursorOrderMismatch => Error::CursorOrderMismatch,
            Self::ZeroLimit => Error::ZeroLimit,
            Self::PrincipalInactive { principal } => Error::PrincipalInactive { principal },
            Self::MissingRight {
                principal,
                ability,
                target,
            } => Error::MissingRight {
                principal,
                ability,
                target,
            },
            Self::RowsOutOfReach {
                ability,
                branch,
                unreachable,
            } => Error::RowsOutOfReach {
                ability,
                branch,
                unreachable,
            },
            Self::DirectWriteForbidden { branch } => Error::DirectWriteForbidden { branch },
            Self::ApproverRequired { branch } => Error::ApproverRequired { branch },
            Self::ActorNotDistinct { principal } => Error::ActorNotDistinct { principal },
            Self::RecordedActorMissing { acting } => Error::RecordedActorMissing { acting },
            Self::DelegationBroken {
                grant,
                parent,
                fault,
            } => Error::DelegationBroken {
                grant,
                parent,
                fault,
            },
            Self::GrantWithdrawn { grant, target } => Error::GrantWithdrawn { grant, target },
            Self::FreshAuthRefused { refusal } => Error::FreshAuthRefused { refusal },
            Self::DeleteForbidden { branch } => Error::DeleteForbidden { branch },
            Self::MergeAsSourceForbidden { branch } => Error::MergeAsSourceForbidden { branch },
            Self::MergeIntoForbidden { branch } => Error::MergeIntoForbidden { branch },
            Self::BranchFromForbidden { branch } => Error::BranchFromForbidden { branch },
            Self::QuorumUnmet { branch, rule } => Error::QuorumUnmet { branch, rule },
            Self::AuthorsUnknown { branch } => Error::AuthorsUnknown { branch },
            Self::ApproverRepeated { approver } => Error::ApproverRepeated { approver },
            Self::CorpusStore(never) => match never {},
        }
    }
}
