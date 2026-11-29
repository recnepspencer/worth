//! Retain a declared action through its installed delivery owner.

use worth_query_declaration::facade::{
    application_operation::ApplicationMutationIntent,
    application_program::{ApplicationAction, ApplicationActionDelivery, ApplicationProgramDefinition},
    application_schema::ApplicationSchema,
};
use worth_query_publication::facade::application_entry::{
    WorthQueryOperationConstructionDenial, WorthQueryOperationDescription, WorthQueryOperationModeFactory,
};

use super::WorthQueryHostSession;

type Mode<S, I, A> =
    <<A as ApplicationAction<S, <I as ApplicationMutationIntent<S>>::Binding>>::Delivery
        as ApplicationActionDelivery<S, <I as ApplicationMutationIntent<S>>::Binding>>::Mode;

impl<Schema, Program> WorthQueryHostSession<'_, Schema, Program>
where
    Schema: ApplicationSchema + 'static,
    Program: ApplicationProgramDefinition<Schema>,
{
    /// Bind a described action to the Session's installed program and select
    /// its declared owning delivery lane. Advancement still requires a fresh request.
    pub fn retain_action<Intent, Action>(
        &self,
        description: WorthQueryOperationDescription<Schema, Intent>,
    ) -> Result<
        <Mode<Schema, Intent, Action> as WorthQueryOperationModeFactory<Schema, Intent, Program, Action>>::Operation,
        (WorthQueryOperationDescription<Schema, Intent>, WorthQueryOperationConstructionDenial),
    >
    where
        Intent: ApplicationMutationIntent<Schema>,
        Action: ApplicationAction<Schema, Intent::Binding>,
        Mode<Schema, Intent, Action>: WorthQueryOperationModeFactory<Schema, Intent, Program, Action>,
    {
        description.retain_operation::<Program, Action>(self.home.runtime())
    }
}
