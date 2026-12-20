//! What a consumer may rely on about a refusal, independent of its message.

/// The stable, machine-readable facts of one refusal variant. Every
/// package error that crosses a public boundary maps each of its variants
/// to one of these through an exhaustive `spec()` table.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ErrorSpec {
    /// A declared public gate rule tag, including on a staged refusal.
    pub gate_reason: Option<&'static str>,
    /// The disclosed witness of a declared gate reason.
    pub gate_subject: Option<crate::EntityId>,
    /// A stable SCREAMING_SNAKE identifier, unique within its error type.
    pub code: &'static str,
    /// What kind of refusal it is, for a caller to act on without reading
    /// its text.
    pub kind: RefusalKind,
    /// Whether resubmitting the identical request could succeed once a
    /// transient condition clears, without the caller changing anything.
    pub retryable: bool,
    /// Whether returning this variant, payload included, to a
    /// principal-bound caller is S8-safe: it cannot distinguish two worlds
    /// that differ only in what that principal may not observe.
    pub s8_oracle_safe: bool,
    /// The HTTP status a transport reports this refusal with.
    pub http_status: u16,
    /// One consumer-facing sentence on how to proceed.
    pub fix_hint: &'static str,
}

impl ErrorSpec {
    /// One row of a package error's `spec()` table.
    pub const fn new(
        code: &'static str,
        kind: RefusalKind,
        retryable: bool,
        s8_oracle_safe: bool,
        http_status: u16,
        fix_hint: &'static str,
    ) -> Self {
        Self {
            gate_reason: None,
            gate_subject: None,
            code,
            kind,
            retryable,
            s8_oracle_safe,
            http_status,
            fix_hint,
        }
    }
}

/// The kind of a refusal. It is a function of the refusal alone and only
/// ever coarsens it: it tells the caller nothing the refusal did not, so a
/// row withheld from the principal and a row that never existed are the
/// same kind ([`RefusalKind::NotFound`]), and [`RefusalKind::Gate`] carries
/// neither a gate id nor a rule tag.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum RefusalKind {
    /// The principal lacks a right, a fresh step-up proof, or sight of a
    /// field the operation needs.
    Authz,
    /// The branch's protection, or its effect posture, forbids the
    /// operation outright, whoever asks.
    Protection,
    /// A merge's approval quorum is unmet, or an approval cannot count.
    Approval,
    /// The gate of the target branch's policy refused the movement.
    Gate,
    /// Another writer, merge or run got there first, a merge left
    /// conflicts unresolved, or a name or key is taken.
    Conflict,
    /// What the caller planned against moved: a merge plan, a branch
    /// head, a pinned snapshot or a stated precondition. Read it again.
    Stale,
    /// The action input or stored subject differs from the approved plan.
    StalePlan,
    /// A relation's declared law, or a reference a write would leave
    /// dangling.
    GraphLaw,
    /// No such entity, branch, commit, bookmark, name or artifact, or one
    /// the principal may not see: the two are never told apart.
    NotFound,
    /// The request is invalid as given: a declared invariant, a value, a
    /// shape, a cursor, a declaration or an undeclared write.
    Validation,
    /// The work stopped (cancelled, timed out or over budget), or the
    /// home or the handle is closing or closed.
    Unavailable,
    /// The home, its storage or its configuration failed; reopen or
    /// restore it.
    Internal,
}
