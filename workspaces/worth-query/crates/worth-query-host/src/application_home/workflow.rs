//! Installs workflow registration into the ordinary Home's program runtime.
use super::WorthQueryApplicationHome;
use worth_query_admission::facade::authentication_event::WorthQueryAuthenticationEventSigningOwner;
use worth_query_declaration::facade::{
    application_program::ApplicationWorkflowSpec, application_schema::ApplicationSchema,
};
use worth_query_execution::facade::application_installation::{
    WorthQueryWorkflowRuntimeBindingDenial, WorthQueryWorkflowVocabulary,
};
use worth_query_installation::facade::WorthQueryInstalledApplicationWorkflowSpec;

impl<Schema: ApplicationSchema + 'static, Program> WorthQueryApplicationHome<Schema, Program> {
    /// Register installed workflow meaning before issuing owned sessions.
    /// Refusal preserves the original Home, installed spec and signing owner.
    pub fn retain_workflow_spec<Spec: ApplicationWorkflowSpec<Schema = Schema>>(
        mut self,
        workflow: WorthQueryInstalledApplicationWorkflowSpec<Schema, Spec>,
        authentication: WorthQueryAuthenticationEventSigningOwner<Schema>,
    ) -> Result<Self, WorthQueryWorkflowHomeBindingRefused<Schema, Spec, Program>> {
        worth_execution::run_with_execution_stack(move || {
            let registered = self
                .with_exclusive_inner(
                    (workflow, authentication),
                    |inner, (workflow, authentication)| {
                        inner.query.register_home_workflow(workflow, authentication)
                    },
                )
                .unwrap_or_else(|(workflow, authentication)| {
                    Err((
                        workflow,
                        authentication,
                        WorthQueryWorkflowRuntimeBindingDenial::RuntimeKeepaliveRetained,
                    ))
                });
            match registered {
                Ok(()) => Ok(self),
                Err((workflow, authentication, denial)) => Err(
                    WorthQueryWorkflowHomeBindingRefused(Box::new(WorkflowBindingCustody {
                        home: self,
                        workflow,
                        authentication,
                        denial,
                    })),
                ),
            }
        })
    }

    /// Look up this Home's installed vocabulary by its declared workflow type.
    pub fn workflow_vocabulary<Spec: ApplicationWorkflowSpec<Schema = Schema>>(
        &self,
    ) -> Option<WorthQueryWorkflowVocabulary<'_, Schema, Spec>> {
        self.query.workflow_vocabulary()
    }

    pub fn retained_workflow_spec<Spec: ApplicationWorkflowSpec<Schema = Schema>>(
        &self,
    ) -> Option<&WorthQueryInstalledApplicationWorkflowSpec<Schema, Spec>> {
        self.query.retained_workflow_spec()
    }

    /// Support the same workflow spec on another rostered program.
    pub fn support_workflow_spec<Spec: ApplicationWorkflowSpec<Schema = Schema>>(
        &mut self,
        workflow: WorthQueryInstalledApplicationWorkflowSpec<Schema, Spec>,
    ) -> Result<
        (),
        (
            WorthQueryInstalledApplicationWorkflowSpec<Schema, Spec>,
            WorthQueryWorkflowRuntimeBindingDenial,
        ),
    > {
        self.with_exclusive_inner(workflow, |inner, workflow| {
            inner.query.support_home_workflow(workflow)
        })
        .unwrap_or_else(|workflow| {
            Err((
                workflow,
                WorthQueryWorkflowRuntimeBindingDenial::RuntimeKeepaliveRetained,
            ))
        })
    }
}

/// No binding failure replaces the original Home or drops the supplied owners.
#[must_use = "binding refusal retains the original Home, spec and signing owner"]
pub struct WorthQueryWorkflowHomeBindingRefused<Schema, Spec, Program>(
    Box<WorkflowBindingCustody<Schema, Spec, Program>>,
)
where
    Schema: ApplicationSchema,
    Spec: ApplicationWorkflowSpec<Schema = Schema>;

struct WorkflowBindingCustody<Schema, Spec, Program>
where
    Schema: ApplicationSchema,
    Spec: ApplicationWorkflowSpec<Schema = Schema>,
{
    home: WorthQueryApplicationHome<Schema, Program>,
    workflow: WorthQueryInstalledApplicationWorkflowSpec<Schema, Spec>,
    authentication: WorthQueryAuthenticationEventSigningOwner<Schema>,
    denial: WorthQueryWorkflowRuntimeBindingDenial,
}
impl<Schema, Spec, Program> WorthQueryWorkflowHomeBindingRefused<Schema, Spec, Program>
where
    Schema: ApplicationSchema,
    Spec: ApplicationWorkflowSpec<Schema = Schema>,
{
    pub fn denial(&self) -> &WorthQueryWorkflowRuntimeBindingDenial {
        &self.0.denial
    }
    pub fn into_parts(
        self,
    ) -> (
        WorthQueryApplicationHome<Schema, Program>,
        WorthQueryInstalledApplicationWorkflowSpec<Schema, Spec>,
        WorthQueryAuthenticationEventSigningOwner<Schema>,
        WorthQueryWorkflowRuntimeBindingDenial,
    ) {
        let WorkflowBindingCustody {
            home,
            workflow,
            authentication,
            denial,
        } = *self.0;
        (home, workflow, authentication, denial)
    }
}
impl<Schema, Spec, Program> std::fmt::Debug
    for WorthQueryWorkflowHomeBindingRefused<Schema, Spec, Program>
where
    Schema: ApplicationSchema,
    Spec: ApplicationWorkflowSpec<Schema = Schema>,
{
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WorthQueryWorkflowHomeBindingRefused")
            .field("denial", &self.0.denial)
            .finish_non_exhaustive()
    }
}

worth_query_admission::query_denial_report!(
    impl [Schema: ApplicationSchema + 'static, Spec: ApplicationWorkflowSpec<Schema = Schema> + 'static, Program: 'static]
    WorthQueryWorkflowHomeBindingRefused<Schema, Spec, Program>,
    "query.host.workflow.binding", "The Home could not bind the workflow.",
    match { Self(custody) => (from &custody.denial) }
);
