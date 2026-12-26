//! Pure relationship-based authorization and S8 disclosure over a borrowed
//! [`FactReader`].
//!
//! An [`Authorizer`] decides what a principal may do, built-in or
//! [domain](AbilityId) abilities alike, from group membership, relation
//! inheritance and time-bounded allow/deny grants (a live deny always
//! dominates), narrowed along delegation chains, and withheld by
//! relation-implied conflict-of-interest rules. A maintained [`ClosureIndex`] answers membership without
//! traversal, under the same budget; an [`Access`] walks the rest on demand,
//! remembering shared ancestors and stopping at the first covering one when
//! no deny can reach. [`Disclosure`] turns rights into a visible
//! [`DisclosedRow`] with per-field influence bits, fenced by the rights the
//! principal still holds at the current head; [`RowFilter`] predicates,
//! ordering, keyset pages, aggregates, BM25 ranking over a heap or paged [`ScopedCorpus`] and
//! the [`ReleaseFence`] read only disclosed rows. [`BranchAuthorization`]
//! governs writes, merges, forks and deletes under [`BranchProtection`],
//! separation of duty compares positively recorded actors, and an
//! [`AuthChallengePolicy`] admits purpose-bound [`FreshAuthProof`]s only from
//! the [`FreshAuthIssuer`] it trusts, which mints them only for a request
//! its [`FreshAuthenticator`] verified. Each field's disclosure, for
//! projection and optional presence alike, is
//! one [`FieldAccess`] decision. Denials
//! are existence-blind: an audience without baseline rights hears only
//! [`DenialReason::NotGranted`], and a withheld optional field is a
//! [`DisclosedOptional::Withheld`] whether set or not.
//! This crate decides; it never mints a read view.
//!
//! ```
//! use worth_authz::{Ability, Audience, Authorizer, Disclosure, FactReader, FieldPolicy, Grant, GrantTarget, PrincipalStatus, RebacPolicy, RelationKind, Rights, RowRef, RowShape, Witnessing};
//! use worth_id::{BranchId, EntityId, ScopeKey, TableId};
//! use worth_value::{Timestamp, Value};
//! struct Facts(Vec<Grant>);
//! impl FactReader for Facts {
//!     fn principal_status(&self, _: EntityId) -> PrincipalStatus { PrincipalStatus::Active }
//!     fn witnesses(&self, _: RowRef, _: &mut Vec<EntityId>) -> Result<Witnessing, worth_authz::Error> { Ok(Witnessing::Own) } fn placement(&self, _: EntityId) -> Result<Option<ScopeKey>, worth_authz::Error> { Ok(Some(ScopeKey::named("private"))) }
//!     fn groups_of(&self, _: EntityId, _: &mut Vec<EntityId>) {} fn related(&self, _: EntityId, _: RelationKind, _: &mut Vec<EntityId>) {}
//!     fn relating(&self, _: EntityId, _: RelationKind, _: &mut Vec<EntityId>) {} fn field(&self, _: EntityId, _: worth_authz::FieldRef) -> Option<Value> { None }
//!     fn grants_on(&self, on: GrantTarget, out: &mut Vec<Grant>) { out.extend(self.0.iter().filter(|grant| grant.target() == on)); }
//! }
//! let id = |slot| EntityId::new(TableId::new(1), slot, 0);
//! let (alice, row) = (id(1), RowRef::new(id(2), ScopeKey::named("private")));
//! let facts = Facts(vec![Grant::allow(id(9), alice, Rights::of(&[Ability::Read]), GrantTarget::Scope(ScopeKey::named("private")))]);
//! let policy = RebacPolicy::new();
//! let audience = Audience::new(alice, BranchId::new(0), Timestamp::from_unix_micros(0));
//! let disclosure = Disclosure::at_head(Authorizer::new(&facts, &policy).access(audience)?);
//! let shape = RowShape::new([FieldPolicy::Open, FieldPolicy::Sensitive]);
//! let seen = disclosure.project(row, &shape, &[Value::Int(3), Value::Int(4)])?.expect("visible");
//! assert!(seen.influence_bit(0) && !seen.influence_bit(1));
//! # Ok::<(), worth_authz::Error>(())
//! ```

#![forbid(unsafe_code)]

mod closure;
mod disclosed;
mod disclosure;
mod error;
mod facts;
mod governance;
mod kernel;
mod ranking;
mod reauth;
mod rebac;

pub use closure::{ClosureDelta, ClosureIndex, ClosureUpdate, DEFAULT_REDERIVE_BUDGET};
pub use disclosed::{
    Aggregate, AggregateValue, Page, PageCursor, ReleaseFence, RowChange, RowFilter, RowOrder,
    SortDirection, SortKey,
};
pub use disclosure::{
    DisclosedField, DisclosedOptional, DisclosedRow, Disclosure, DisclosureReads, FieldAccess,
    FieldMask, FieldPolicy, RowDisclosure, RowShape,
};
pub use error::{Error, StoreFault};
pub use facts::{
    effective_rights, may_ever_hold, plugin_forbidden_rights, Ability, AbilityId, FactReader,
    FieldRef, Grant, GrantEffect, GrantParts, GrantTarget, PrincipalStatus, PurposeId,
    RelationKind, Rights, RowRef, Witnessing,
};
pub use governance::{
    require_distinct_recorded_actor, ActionApprovalRequest, ApprovalClause, ApprovalDiscard,
    ApprovalFreshness, ApprovalSubject, AuthorSet, BranchAdmission, BranchAuthorization,
    BranchIntent, BranchOperation, BranchPolicyId, BranchProtection, Bypass, ExtraClauses, GateId,
    MergeAdmission, MergeRequest, ProtectionRule, PublicationEdit, PublicationEdits, QuorumExpr,
    QuorumProgress, QuorumRequest, RebacMergeGate, RefOrigin, RuleId, ScopeWriteProbe,
    SignedAction, WriteAdmission, WriteRequest,
};
pub use ranking::{
    CorpusEdit, CorpusEntry, CorpusRoots, CorpusStats, CorpusStore, DocumentKey, PostingKey,
    RankedRow, ScopedCorpus, TextDocument,
};
pub use reauth::{
    AuthChallenge, AuthChallengePolicy, AuthenticatedEvent, FreshAuthAdmission, FreshAuthDecision,
    FreshAuthIssuer, FreshAuthProof, FreshAuthRefusal, FreshAuthRequest, FreshAuthenticator,
    IntentDigest,
};
pub use rebac::{
    Access, Audience, Authorizer, Comparison, Decision, DelegationFault, DenialReason, Hop,
    HopDirection, HopPredicate, PartitionAccess, PathEffect, PathRule, RebacPolicy,
    DEFAULT_TRAVERSAL_BUDGET, MAX_DELEGATION_DEPTH,
};
