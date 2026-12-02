//! Single-pass subject reachability for batch scope checks (`check_many`)
//! and branch-pruned keyset-paginated list scoping (`lookup_resources`).
//!
//! Computes the principal's reachable scope set once at the selected basis
//! (reusing the per-scope incrementally invalidated `SubjectReachCache` when
//! commits touched none of its dependency footprint), short-circuits outsiders
//! with an empty reachable set without scanning candidates or tables, and
//! preserves fork-ceiling intersection identically to point-by-point checks.

mod reach;

use std::marker::PhantomData;
use std::num::NonZeroUsize;

use worth_query_admission::facade::authenticated_principal::{
    WorthQueryAuthenticatedExternalPrincipal, WorthQueryRequestScope,
};
use worth_query_declaration::facade::application_schema::fragment::RecordSelection;
use worth_query_declaration::facade::application_schema::{
    ApplicationAbilityRef, ApplicationBindingContext, ApplicationSchema,
};

use self::reach::ResolvedAsker;
use super::{
    WorthQueryAbilityEligibility as Verdict, WorthQueryAbilityEligibilityDenial as Denial,
    WorthQueryAbilityKey, WorthQueryEligibilityBasis,
};
use crate::domain_computation::authorization::admission::admit_request;
use crate::domain_computation::primary_graph::{
    WorthQueryAdvancementPhase, WorthQueryEntityResolutionDenialKind,
    WorthQueryEntityResolutionRefusalKind, WorthQueryPrimaryGraphApplicationRuntime,
};

/// One ability and scope identifier field shared at compile time, used for
/// batch scope eligibility (`eligible_scopes`) and branch-pruned list scoping
/// (`accessible_scopes`).
pub struct WorthQueryScopeEligibilityQuestion<Schema, Context, Ability, Field: RecordSelection> {
    ability: ApplicationAbilityRef<Schema, Ability, Field::Entity>,
    field: Field,
    _context: PhantomData<fn() -> Context>,
}

impl<Schema, Context, Ability, Field>
    WorthQueryScopeEligibilityQuestion<Schema, Context, Ability, Field>
where
    Schema: ApplicationSchema,
    Context: ApplicationBindingContext<Schema>,
    Field: RecordSelection,
{
    pub fn new(
        _context: Context,
        ability: ApplicationAbilityRef<Schema, Ability, Field::Entity>,
        field: Field,
    ) -> Self {
        Self {
            ability,
            field,
            _context: PhantomData,
        }
    }

    pub const fn ability(&self) -> WorthQueryAbilityKey {
        WorthQueryAbilityKey::of(self.ability)
    }

    pub const fn field(&self) -> Field {
        self.field
    }
}

/// Per-scope verdicts for one principal across candidate scope identifiers,
/// preserving candidate order and reporting outsider short-circuit / cache reuse.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryScopeEligibilityBatch<Value> {
    entries: Vec<(Value, Verdict)>,
    short_circuited_empty: bool,
    reused_cache: bool,
}

impl<Value> WorthQueryScopeEligibilityBatch<Value> {
    pub fn iter(&self) -> impl Iterator<Item = (&Value, Verdict)> {
        self.entries.iter().map(|(value, verdict)| (value, *verdict))
    }

    pub fn eligible(&self) -> impl Iterator<Item = &Value> {
        self.entries
            .iter()
            .filter(|(_, verdict)| verdict.is_eligible())
            .map(|(value, _)| value)
    }

    pub fn verdict(&self, value: &Value) -> Option<Verdict>
    where
        Value: PartialEq,
    {
        self.entries
            .iter()
            .find(|(candidate, _)| candidate == value)
            .map(|(_, verdict)| *verdict)
    }

    pub fn into_entries(self) -> Vec<(Value, Verdict)> {
        self.entries
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub const fn short_circuited_empty(&self) -> bool {
        self.short_circuited_empty
    }

    pub const fn reused_cache(&self) -> bool {
        self.reused_cache
    }
}

/// One keyset-paginated page of scope identifiers reachable by the asking
/// principal under an installed ability policy.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryAccessibleScopePage<Value> {
    scopes: Vec<Value>,
    has_more: bool,
    next_cursor: Option<Value>,
    total_reachable: usize,
    short_circuited_empty: bool,
    reused_cache: bool,
}

impl<Value> WorthQueryAccessibleScopePage<Value> {
    pub fn scopes(&self) -> &[Value] {
        &self.scopes
    }

    pub fn into_scopes(self) -> Vec<Value> {
        self.scopes
    }

    pub const fn has_more(&self) -> bool {
        self.has_more
    }

    pub const fn next_cursor(&self) -> Option<&Value> {
        self.next_cursor.as_ref()
    }

    pub const fn total_reachable(&self) -> usize {
        self.total_reachable
    }

    pub const fn short_circuited_empty(&self) -> bool {
        self.short_circuited_empty
    }

    pub const fn reused_cache(&self) -> bool {
        self.reused_cache
    }
}

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    /// Batch scope eligibility (`check_many`): computes the asker's reachable
    /// scope set once (reusing the incrementally invalidated reach cache when
    /// valid) and answers every candidate in `O(log |reachable|)`.
    pub fn observe_scope_batch_eligibility<Context, Ability, Field>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        basis: WorthQueryEligibilityBasis<'_>,
        asker: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        request: &WorthQueryRequestScope,
        question: &WorthQueryScopeEligibilityQuestion<Schema, Context, Ability, Field>,
        candidates: &[Field::Value],
    ) -> Result<WorthQueryScopeEligibilityBatch<Field::Value>, Denial>
    where
        Context: ApplicationBindingContext<Schema>,
        Field: RecordSelection,
        Field::Value: Clone,
    {
        let (execution, head, pinned, requirement, asker_state, mut native) =
            self.prepare_scope_reach(phase, basis, asker, request, question)?;
        let principal = match asker_state {
            ResolvedAsker::Admitted(id) => id,
            ResolvedAsker::Refused(refusal) => {
                let verdict = Verdict::of_refusal(refusal);
                let entries = candidates.iter().cloned().map(|v| (v, verdict)).collect();
                return Ok(WorthQueryScopeEligibilityBatch {
                    entries,
                    short_circuited_empty: true,
                    reused_cache: false,
                });
            }
        };
        let subject = pinned.as_ref().unwrap_or(&head);
        let reach = self.resolve_governed_subject_reach(
            &execution,
            subject,
            principal,
            requirement,
            &mut native,
        )?;
        if reach.scopes.is_empty() {
            let entries = candidates
                .iter()
                .cloned()
                .map(|v| (v, Verdict::Denied))
                .collect();
            return Ok(WorthQueryScopeEligibilityBatch {
                entries,
                short_circuited_empty: true,
                reused_cache: reach.reused_cache,
            });
        }
        let mut entries = Vec::with_capacity(candidates.len());
        for candidate in candidates {
            admit_request(request, requirement.ability()).map_err(Denial::Authorization)?;
            let verdict = match subject.resolve_entity_selector_admitted_with_native_access(
                &execution,
                question.field(),
                candidate,
                request,
                &mut native,
            ) {
                Ok(identity) => Verdict::of_policy(reach.scopes.contains(&identity.entity_id())),
                Err(denial)
                    if denial.kind()
                        == WorthQueryEntityResolutionDenialKind::Refused(
                            WorthQueryEntityResolutionRefusalKind::UnknownEntity,
                        ) =>
                {
                    Verdict::Denied
                }
                Err(denial) => return Err(Denial::Scope(denial)),
            };
            entries.push((candidate.clone(), verdict));
        }
        Ok(WorthQueryScopeEligibilityBatch {
            entries,
            short_circuited_empty: reach.short_circuited_empty,
            reused_cache: reach.reused_cache,
        })
    }

    /// Branch-pruned, keyset-paginated list scoping (`lookup_resources`):
    /// resolves the asker's reachable scope entities once and reads ONLY the
    /// scope identifier field on reachable entities, short-circuiting outsiders
    /// with zero table scans.
    pub fn observe_accessible_scopes<Context, Ability, Field>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        basis: WorthQueryEligibilityBasis<'_>,
        asker: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        request: &WorthQueryRequestScope,
        question: &WorthQueryScopeEligibilityQuestion<Schema, Context, Ability, Field>,
        width: NonZeroUsize,
        after: Option<&Field::Value>,
    ) -> Result<WorthQueryAccessibleScopePage<Field::Value>, Denial>
    where
        Context: ApplicationBindingContext<Schema>,
        Field: RecordSelection,
        Field::Value: Clone + Ord,
    {
        let (execution, head, pinned, requirement, asker_state, mut native) =
            self.prepare_scope_reach(phase, basis, asker, request, question)?;
        let principal = match asker_state {
            ResolvedAsker::Admitted(id) => id,
            ResolvedAsker::Refused(_) => {
                return Ok(WorthQueryAccessibleScopePage {
                    scopes: Vec::new(),
                    has_more: false,
                    next_cursor: None,
                    total_reachable: 0,
                    short_circuited_empty: true,
                    reused_cache: false,
                });
            }
        };
        let subject = pinned.as_ref().unwrap_or(&head);
        let reach = self.resolve_governed_subject_reach(
            &execution,
            subject,
            principal,
            requirement,
            &mut native,
        )?;
        if reach.scopes.is_empty() {
            return Ok(WorthQueryAccessibleScopePage {
                scopes: Vec::new(),
                has_more: false,
                next_cursor: None,
                total_reachable: 0,
                short_circuited_empty: true,
                reused_cache: reach.reused_cache,
            });
        }
        let mut decoded = self.decode_reachable_scope_keys(
            &execution,
            subject,
            question.field(),
            request,
            &reach.scopes,
            &mut native,
        )?;
        decoded.sort();
        let total_reachable = decoded.len();
        let start = after.map_or(0, |cursor| decoded.partition_point(|value| value <= cursor));
        let remaining = &decoded[start..];
        let limit = width.get();
        let has_more = remaining.len() > limit;
        let scopes: Vec<Field::Value> = remaining.iter().take(limit).cloned().collect();
        let next_cursor = if has_more { scopes.last().cloned() } else { None };
        Ok(WorthQueryAccessibleScopePage {
            scopes,
            has_more,
            next_cursor,
            total_reachable,
            short_circuited_empty: false,
            reused_cache: reach.reused_cache,
        })
    }
}
