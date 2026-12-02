//! Single-pass subject reachability for batch scope checks (`check_many`)
//! and branch-pruned keyset-paginated list scoping (`lookup_resources`).
//!
//! Computes the principal's reachable scope set once at the selected basis
//! (reusing the kept set while commits touch none of its dependency
//! footprint), narrows it by every fork ceiling as point checks do, and reads
//! scope keys only from reachable entities. An outsider reaches nothing and
//! reads no keys.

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
use crate::domain_computation::primary_graph::resolution::WorthQueryCandidatePrincipalRefusal;
use crate::domain_computation::primary_graph::{
    WorthQueryAdvancementPhase, WorthQueryPrimaryGraphApplicationRuntime,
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
        self.entries
            .iter()
            .map(|(value, verdict)| (value, *verdict))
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
    /// Batch scope eligibility (`check_many`): a candidate is eligible when
    /// some scope the asker reaches carries it as its key. Candidates are
    /// never looked up among scopes the asker cannot reach, so the verdicts
    /// disclose nothing about those.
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
        Field::Value: Clone + Ord,
    {
        let reachable = match self.reachable_keys(phase, basis, asker, request, question)? {
            Ok(reachable) => reachable,
            Err(refusal) => {
                let verdict = Verdict::of_refusal(refusal);
                let entries = candidates.iter().cloned().map(|v| (v, verdict)).collect();
                return Ok(WorthQueryScopeEligibilityBatch {
                    entries,
                    short_circuited_empty: true,
                    reused_cache: false,
                });
            }
        };
        let entries = candidates
            .iter()
            .map(|candidate| {
                let eligible = reachable.keys.binary_search(candidate).is_ok();
                (candidate.clone(), Verdict::of_policy(eligible))
            })
            .collect();
        Ok(WorthQueryScopeEligibilityBatch {
            entries,
            short_circuited_empty: reachable.keys.is_empty(),
            reused_cache: reachable.reused_cache,
        })
    }

    /// Branch-pruned, keyset-paginated list scoping (`lookup_resources`):
    /// the distinct keys of the scopes the asker reaches, ascending, read only
    /// from reachable entities.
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
        let reachable = self
            .reachable_keys(phase, basis, asker, request, question)?
            .unwrap_or_default();
        let keys = reachable.keys;
        // Keys are distinct, so a cursor never hides an unseen key.
        let start = after.map_or(0, |cursor| keys.partition_point(|key| key <= cursor));
        let remaining = &keys[start..];
        let has_more = remaining.len() > width.get();
        let scopes: Vec<Field::Value> = remaining.iter().take(width.get()).cloned().collect();
        let next_cursor = if has_more {
            scopes.last().cloned()
        } else {
            None
        };
        Ok(WorthQueryAccessibleScopePage {
            scopes,
            has_more,
            next_cursor,
            total_reachable: keys.len(),
            short_circuited_empty: keys.is_empty(),
            reused_cache: reachable.reused_cache,
        })
    }

    /// The distinct keys of every scope the asker reaches at the selected
    /// basis, or why the asker was refused.
    fn reachable_keys<Context, Ability, Field>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        basis: WorthQueryEligibilityBasis<'_>,
        asker: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        request: &WorthQueryRequestScope,
        question: &WorthQueryScopeEligibilityQuestion<Schema, Context, Ability, Field>,
    ) -> Result<Result<ReachableKeys<Field::Value>, WorthQueryCandidatePrincipalRefusal>, Denial>
    where
        Context: ApplicationBindingContext<Schema>,
        Field: RecordSelection,
        Field::Value: Ord,
    {
        let (execution, head, pinned, requirement, asker_state, mut native) =
            self.prepare_scope_reach(phase, basis, asker, request, question)?;
        let principal = match asker_state {
            ResolvedAsker::Admitted(id) => id,
            ResolvedAsker::Refused(refusal) => return Ok(Err(refusal)),
        };
        let subject = pinned.as_ref().unwrap_or(&head);
        let reach = self.resolve_governed_subject_reach(
            &execution,
            subject,
            pinned.is_some(),
            principal,
            requirement,
            &mut native,
        )?;
        let keys = if reach.scopes.is_empty() {
            Vec::new()
        } else {
            self.reachable_scope_keys(
                &execution,
                subject,
                question.field(),
                request,
                &reach.scopes,
                &mut native,
            )?
        };
        Ok(Ok(ReachableKeys {
            keys,
            reused_cache: reach.reused_cache,
        }))
    }
}

struct ReachableKeys<Value> {
    keys: Vec<Value>,
    reused_cache: bool,
}

impl<Value> Default for ReachableKeys<Value> {
    fn default() -> Self {
        Self {
            keys: Vec::new(),
            reused_cache: false,
        }
    }
}
