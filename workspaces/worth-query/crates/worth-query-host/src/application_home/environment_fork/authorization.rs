//! The abilities a program names for its forks, and who is asking.

use std::borrow::Borrow;

use worth_query_admission::facade::authenticated_principal::{
    WorthQueryAuthenticatedExternalPrincipal, WorthQueryRequestScope,
};
use worth_query_declaration::facade::application_schema::{
    fragment::RecordSelection, ApplicationBindingContext, ApplicationEffectRef, ApplicationSchema,
};
use worth_query_execution::facade::{
    application_contribution::WorthQueryAdvancementPhase,
    application_home_integration::WorthQueryScopedEffectAuthority,
    eligibility::{
        WorthQueryAbilityEligibility, WorthQueryAbilityEligibilityDenial,
        WorthQueryEligibilityQuestion,
    },
};
use worth_query_publication::facade::application_entry::WorthQueryApplicationRequest;

use super::ForkDenial;

/// An ability over an environment.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ForkAbility {
    ForkEnvironment,
    ImpersonateInSandbox,
    LiveOutboundOverride,
}

pub(in crate::application_home) type Verdict =
    Result<WorthQueryAbilityEligibility, WorthQueryAbilityEligibilityDenial>;
pub(in crate::application_home) type Ask<Schema> = Box<
    dyn Fn(
            &WorthQueryApplicationRequest<'_, '_, '_, Schema>,
            &WorthQueryAdvancementPhase<'_>,
        ) -> Verdict
        + Send
        + Sync,
>;

/// The installed abilities that govern forking one program's Home. An ability
/// a program does not name is held by nobody.
pub struct ForkAuthorization<Schema> {
    fork: Ask<Schema>,
    impersonate: Option<Ask<Schema>>,
    live_outbound: Option<Ask<Schema>>,
    scoped: WorthQueryScopedEffectAuthority<Schema>,
}

impl<Schema: ApplicationSchema> ForkAuthorization<Schema> {
    /// Forking needs the question's ability on the question's scope.
    pub fn forking<Context, Ability, Field>(
        question: WorthQueryEligibilityQuestion<Schema, Context, Ability, Field>,
    ) -> Self
    where
        Context: ApplicationBindingContext<Schema> + 'static,
        Ability: 'static,
        Field: RecordSelection + Send + Sync + 'static,
        Field::Value: Clone + Send + Sync,
    {
        Self {
            fork: ask(question),
            impersonate: None,
            live_outbound: None,
            scoped: WorthQueryScopedEffectAuthority::default(),
        }
    }

    /// Acting as another principal in a sandbox also needs this ability.
    pub fn impersonating<Context, Ability, Field>(
        mut self,
        question: WorthQueryEligibilityQuestion<Schema, Context, Ability, Field>,
    ) -> Self
    where
        Context: ApplicationBindingContext<Schema> + 'static,
        Ability: 'static,
        Field: RecordSelection + Send + Sync + 'static,
        Field::Value: Clone + Send + Sync,
    {
        self.impersonate = Some(ask(question));
        self
    }

    /// Sending a fork's own effects also needs this ability.
    pub fn sending<Context, Ability, Field>(
        mut self,
        question: WorthQueryEligibilityQuestion<Schema, Context, Ability, Field>,
    ) -> Self
    where
        Context: ApplicationBindingContext<Schema> + 'static,
        Ability: 'static,
        Field: RecordSelection + Send + Sync + 'static,
        Field::Value: Clone + Send + Sync,
    {
        self.live_outbound = Some(ask(question));
        self
    }

    /// A scoped fork sends `effect`'s class only while its forker holds this
    /// ability, judged in live production when the fork is created and again
    /// at every contact. A class no ability governs is sent by no scoped fork.
    pub fn scoped_sending<Effect, Payload, Context, Ability, Field>(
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
        self.scoped = self.scoped.sending(effect, question);
        self
    }

    /// The abilities that govern what scoped forks send.
    pub(in crate::application_home) const fn scoped_effects(
        &self,
    ) -> &WorthQueryScopedEffectAuthority<Schema> {
        &self.scoped
    }

    /// Refuse unless the request's principal holds `ability` at its branch.
    pub(in crate::application_home) fn require(
        &self,
        ability: ForkAbility,
        request: &WorthQueryApplicationRequest<'_, '_, '_, Schema>,
        phase: &WorthQueryAdvancementPhase<'_>,
    ) -> Result<(), ForkDenial> {
        let asked = match ability {
            ForkAbility::ForkEnvironment => Some(&self.fork),
            ForkAbility::ImpersonateInSandbox => self.impersonate.as_ref(),
            ForkAbility::LiveOutboundOverride => self.live_outbound.as_ref(),
        };
        let asked = asked.ok_or(ForkDenial::AbilityNotDeclared(ability))?;
        match asked(request, phase) {
            Ok(verdict) if verdict.is_eligible() => Ok(()),
            Ok(_) => Err(ForkDenial::AbilityDenied(ability)),
            Err(cause) => Err(ForkDenial::Ability(cause)),
        }
    }
}

/// Give the Home's runtime the abilities every scoped fork contact is judged
/// by. The Home's fork abilities are fixed as it opens, so the first install
/// is the only one.
pub(in crate::application_home) fn install_scoped_effects<Schema: ApplicationSchema>(
    graph: &worth_query_execution::facade::primary_graph::WorthQueryPrimaryGraphApplicationRuntime<
        Schema,
    >,
    authorization: &ForkAuthorization<Schema>,
) {
    let _ = worth_query_execution::facade::application_home_integration::install_home_scoped_effect_authority(
        graph,
        authorization.scoped_effects().clone(),
    );
}

pub(in crate::application_home) fn ask<Schema, Context, Ability, Field>(
    question: WorthQueryEligibilityQuestion<Schema, Context, Ability, Field>,
) -> Ask<Schema>
where
    Schema: ApplicationSchema,
    Context: ApplicationBindingContext<Schema> + 'static,
    Ability: 'static,
    Field: RecordSelection + Send + Sync + 'static,
    Field::Value: Clone + Send + Sync,
{
    Box::new(move |request, phase| request.observe_eligibility(phase, &question))
}

/// The principal acting on a fork it holds, and its request's deadline and
/// cancellation.
pub struct AuthContext<Schema> {
    principal: WorthQueryAuthenticatedExternalPrincipal<Schema>,
    scope: WorthQueryRequestScope,
}

impl<Schema> AuthContext<Schema> {
    pub fn new(
        principal: impl Borrow<WorthQueryAuthenticatedExternalPrincipal<Schema>>,
        scope: &WorthQueryRequestScope,
    ) -> Self {
        Self {
            principal: principal.borrow().clone(),
            scope: scope.clone(),
        }
    }

    pub(super) const fn principal(&self) -> &WorthQueryAuthenticatedExternalPrincipal<Schema> {
        &self.principal
    }

    pub(super) const fn scope(&self) -> &WorthQueryRequestScope {
        &self.scope
    }
}
