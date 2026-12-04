use worth_relational_contracts::internal_port::identity::data::primitives::KindId;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RelationalAuthorizationPlanDenial {
    NoPaths,
    /// A path names a materialization but is not a plain chain of single
    /// steps and closure-answered transitive steps (no predicates, field
    /// constraints, anchors, pinned segment, related-entity or adjacency
    /// constraints, universal steps, or transitive steps without a closure).
    UnsupportedPathMaterialization {
        path: usize,
    },
    DiscontinuousTraversal {
        path: usize,
        traversal: usize,
        expected: KindId,
        actual: KindId,
    },
    PathEndsAtWrongKind {
        path: usize,
        expected: KindId,
        actual: KindId,
    },
    PredicateOutsidePath {
        path: usize,
        ordinal: usize,
        traversals: usize,
    },
    PredicateTargetsWrongKind {
        path: usize,
        ordinal: usize,
        expected: KindId,
        actual: KindId,
    },
    PredicateFieldPathNotSingle {
        path: usize,
        ordinal: usize,
        fields: usize,
    },
    FieldConstraintOutsidePath {
        path: usize,
        constraint: usize,
        ordinal: usize,
        traversals: usize,
    },
    FieldConstraintTargetsWrongKind {
        path: usize,
        constraint: usize,
        ordinal: usize,
        expected: KindId,
        actual: KindId,
    },
    FieldConstraintPathNotSingle {
        path: usize,
        constraint: usize,
        ordinal: usize,
        fields: usize,
    },
    EntityAnchorOutsidePath {
        path: usize,
        ordinal: usize,
        traversals: usize,
    },
    EntityAnchorTargetsWrongKind {
        path: usize,
        ordinal: usize,
        expected: KindId,
        actual: KindId,
    },
    RelatedEntityOutsidePath {
        path: usize,
        ordinal: usize,
        traversals: usize,
    },
    RelatedEntityStartsAtWrongKind {
        path: usize,
        ordinal: usize,
        expected: KindId,
        actual: KindId,
    },
    ExactAdjacencyOutsidePath {
        path: usize,
        ordinal: usize,
        traversals: usize,
    },
    ExactAdjacencyStartsAtWrongKind {
        path: usize,
        ordinal: usize,
        expected: KindId,
        actual: KindId,
    },
    InvalidTransitiveTraversal {
        path: usize,
        traversal: usize,
    },
    /// A field constraint reads an entity reached before an `All` step and is
    /// judged after it. `All` keeps one witness per reached entity, so the
    /// constraint would see an arbitrary predecessor and could drop a match.
    ConstraintAcrossAllTraversal {
        path: usize,
        constraint: usize,
        traversal: usize,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RelationalAuthorizationObservationDenial {
    Execution(worth_relational_contracts::internal_port::execution::denial_cause::RelationalExecutionDenialCause),
    ForeignRuntime {
        expected_runtime_instance_id: u64,
        actual_runtime_instance_id: u64,
    },
    SnapshotUnavailable,
    PrincipalUnavailableOrWrongKind,
    ScopeUnavailableOrWrongKind,
    ObservationIdentityExhausted,
    PreparationAccountingOverflow,
    TransitiveDepthExhausted { maximum_depth: u32 },
}

impl std::fmt::Display for RelationalAuthorizationPlanDenial {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("The authorization observation plan is invalid.")
    }
}

impl std::error::Error for RelationalAuthorizationPlanDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        None
    }
}

impl std::fmt::Display for RelationalAuthorizationObservationDenial {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Execution(_) => "The authorization observation stopped during execution.",
            Self::ForeignRuntime { .. } => "The observation belongs to another runtime.",
            Self::SnapshotUnavailable => "The authorization snapshot is unavailable.",
            Self::PrincipalUnavailableOrWrongKind => {
                "The authorization principal is unavailable or has the wrong kind."
            }
            Self::ScopeUnavailableOrWrongKind => {
                "The authorization scope is unavailable or has the wrong kind."
            }
            Self::ObservationIdentityExhausted => {
                "Authorization observation identities are exhausted."
            }
            Self::TransitiveDepthExhausted { .. } => {
                "A deny traversal could not complete within its depth bound."
            }
            Self::PreparationAccountingOverflow => {
                "Authorization observation accounting overflowed."
            }
        })
    }
}

impl std::error::Error for RelationalAuthorizationObservationDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Execution(cause) => Some(cause),
            _ => None,
        }
    }
}
