use super::super::WorthQueryApplicationOutputProjectionDenial;

/// Owning refusal reason for reading a prior binding's admitted output.
/// Absence of the binding is distinct from a missing member in present output.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryPriorOutputDenialKind {
    ExecutionRequest(worth_relational::facade::transactions::RelationalExecutionDenialCause),
    Unavailable,
    /// The selected correspondence was committed under a different output
    /// contract than the role's.
    ForeignContract,
    MissingRole,
    /// The role's cardinality differs from the one the prior binding's
    /// installed contract records for it.
    CardinalityMismatch,
    ActionMismatch,
    EntityMismatch,
    OutputUnavailable,
    UndeclaredDecisionTarget,
    WorkBudgetExceeded,
}

/// Query's sealed refusal to resolve one prior role or family member.
/// A handler may inspect this error through `HandlerExecutionDenial::downcast`;
/// it is neither a prior entity identity nor permission to publish a candidate.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryPriorOutputDenial {
    kind: WorthQueryPriorOutputDenialKind,
    role: String,
}

impl WorthQueryPriorOutputDenial {
    pub const fn kind(&self) -> WorthQueryPriorOutputDenialKind {
        self.kind
    }

    pub fn role(&self) -> &str {
        &self.role
    }

    pub fn new(kind: WorthQueryPriorOutputDenialKind, role: impl Into<String>) -> Self {
        Self {
            kind,
            role: role.into(),
        }
    }

    pub fn projection(role: &str, denial: WorthQueryApplicationOutputProjectionDenial) -> Self {
        let kind = match denial {
            // A member name that fails validation cannot have been bound.
            WorthQueryApplicationOutputProjectionDenial::MissingRole
            | WorthQueryApplicationOutputProjectionDenial::InvalidMemberSuffix(_) => {
                WorthQueryPriorOutputDenialKind::MissingRole
            }
            WorthQueryApplicationOutputProjectionDenial::CardinalityMismatch => {
                WorthQueryPriorOutputDenialKind::CardinalityMismatch
            }
            WorthQueryApplicationOutputProjectionDenial::ForeignBinding => {
                WorthQueryPriorOutputDenialKind::Unavailable
            }
            WorthQueryApplicationOutputProjectionDenial::ForeignContract => {
                WorthQueryPriorOutputDenialKind::ForeignContract
            }
            WorthQueryApplicationOutputProjectionDenial::ActionMismatch => {
                WorthQueryPriorOutputDenialKind::ActionMismatch
            }
            WorthQueryApplicationOutputProjectionDenial::EntityMismatch => {
                WorthQueryPriorOutputDenialKind::EntityMismatch
            }
        };
        Self::new(kind, role)
    }
}

impl std::fmt::Display for WorthQueryPriorOutputDenial {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "prior output denied: {:?} ({})",
            self.kind, self.role
        )
    }
}

impl std::error::Error for WorthQueryPriorOutputDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match &self.kind {
            WorthQueryPriorOutputDenialKind::ExecutionRequest(cause) => Some(cause),
            _ => None,
        }
    }
}
