//! The authority a scoped fork's forker must hold to send each class.
//!
//! A program names one ability question per class a scoped fork may send. The
//! forker must hold it when the fork is created, and it is asked again at
//! every contact: the forker's verdict is read in live production, so a
//! revocation there holds every later contact back. A class no question
//! governs is sent by no scoped fork.
use super::WorthQueryPrimaryGraphApplicationRuntime;
use std::collections::BTreeMap;
use std::sync::Arc;
use worth_query_admission::facade::authenticated_principal::{
    WorthQueryAuthenticatedExternalPrincipal, WorthQueryRequestScope,
};
use worth_query_declaration::facade::application_schema::fragment::RecordSelection;
use worth_query_declaration::facade::application_schema::{
    ApplicationBindingContext, ApplicationEffectRef, ApplicationSchema,
};
use worth_query_declaration::facade::authentication::WorthQueryExternalPrincipalIdentity;
use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;

use crate::domain_computation::authorization::eligibility::WorthQueryEligibilityQuestion;

type Judge<Schema> = Arc<
    dyn Fn(
            &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
            &WorthQueryAdvancementPhase<'_>,
            &WorthQueryRequestScope,
            &WorthQueryExternalPrincipalIdentity,
        ) -> bool
        + Send
        + Sync,
>;

/// The ability question governing each class a scoped fork may send.
pub struct WorthQueryScopedEffectAuthority<Schema> {
    classes: BTreeMap<&'static str, Judge<Schema>>,
}

impl<Schema> Default for WorthQueryScopedEffectAuthority<Schema> {
    fn default() -> Self {
        Self {
            classes: BTreeMap::new(),
        }
    }
}

impl<Schema> Clone for WorthQueryScopedEffectAuthority<Schema> {
    fn clone(&self) -> Self {
        Self {
            classes: self.classes.clone(),
        }
    }
}

impl<Schema: ApplicationSchema> WorthQueryScopedEffectAuthority<Schema> {
    /// Sending `effect` from a scoped fork needs the question's ability.
    pub fn sending<Effect, Payload, Context, Ability, Field>(
        mut self,
        effect: ApplicationEffectRef<Schema, Effect, Payload>,
        question: WorthQueryEligibilityQuestion<Schema, Context, Ability, Field>,
    ) -> Self
    where
        Context: ApplicationBindingContext<Schema> + 'static,
        Ability: 'static,
        Field: RecordSelection + Send + Sync + 'static,
        Field::Value: Clone + Send + Sync,
    {
        let judge: Judge<Schema> = Arc::new(move |runtime, phase, request, identity| {
            runtime
                .observe_production_eligibility(phase, request, identity, &question)
                .is_ok_and(|verdict| verdict.is_eligible())
        });
        self.classes.insert(effect.name(), judge);
        self
    }

    /// Whether a question governs `class` at all.
    pub fn governs(&self, class: &str) -> bool {
        self.classes.contains_key(class)
    }

    /// Whether `principal` holds the authority to send `class`, judged in
    /// live production now. Asking about oneself discloses nothing.
    fn permits_principal(
        &self,
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        phase: &WorthQueryAdvancementPhase<'_>,
        request: &WorthQueryRequestScope,
        principal: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        class: &str,
    ) -> bool {
        !principal.is_expired()
            && self.permits(runtime, phase, request, principal.identity(), class)
    }

    /// Whether the recorded `forker` still holds the authority to send
    /// `class`. Anything that cannot be established refuses.
    pub(crate) fn permits(
        &self,
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        phase: &WorthQueryAdvancementPhase<'_>,
        request: &WorthQueryRequestScope,
        forker: &WorthQueryExternalPrincipalIdentity,
        class: &str,
    ) -> bool {
        self.classes
            .get(class)
            .is_some_and(|judge| judge(runtime, phase, request, forker))
    }
}

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    /// Ask for the principal's current grant when the installed policy governs the class.
    pub fn scoped_effect_eligibility(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        request: &WorthQueryRequestScope,
        principal: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        class: &str,
    ) -> Option<bool> {
        self.scoped_effect_authority
            .get()
            .filter(|authority| authority.governs(class))
            .map(|authority| authority.permits_principal(self, phase, request, principal, class))
    }

    /// Install the Home's scoped fork authority, once. Until one is installed
    /// no scoped fork sends anything.
    pub fn install_scoped_effect_authority(
        &self,
        authority: WorthQueryScopedEffectAuthority<Schema>,
    ) -> bool {
        self.scoped_effect_authority.set(authority).is_ok()
    }
}
