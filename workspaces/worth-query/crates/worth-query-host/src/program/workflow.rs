//! Attach and inspect the Home's installed workflow vocabulary.

use worth_query_admission::facade::authentication_event::WorthQueryAuthenticationEventSigningOwner;
use worth_query_declaration::facade::application_program::ApplicationWorkflowSpec;
use worth_query_execution::facade::application_installation::{
    WorthQueryWorkflowRuntimeBindingDenial, WorthQueryWorkflowVocabulary,
};
use worth_query_installation::facade::{
    WorthQueryApplicationWorkflowResourceCeiling, WorthQueryApplicationWorkflowSpecInstallation,
    WorthQueryInstalledApplicationWorkflowSpec,
};

use crate::application_home::WorthQueryWorkflowHomeBindingRefused;

use super::{Home, InstallableProgram};

impl<P: InstallableProgram> Home<P> {
    /// Use the exact installed schema and program when checking a workflow spec.
    pub fn workflow_installation<Spec: ApplicationWorkflowSpec<Schema = P::Schema>>(
        &self,
        resources: WorthQueryApplicationWorkflowResourceCeiling,
    ) -> WorthQueryApplicationWorkflowSpecInstallation<'_, P::Schema, Spec, P> {
        let runtime = self.home.runtime();
        WorthQueryApplicationWorkflowSpecInstallation::begin(
            runtime.installed_schema(),
            runtime.installed_program(),
            resources,
        )
    }

    /// The installed schema used to bind the workflow's signing owner.
    pub fn installed_schema(
        &self,
    ) -> &worth_query_installation::facade::WorthQueryInstalledApplicationSchema<P::Schema> {
        self.home.runtime().installed_schema()
    }

    /// Register the workflow before issuing owned sessions. A refusal retains
    /// the Home, installed spec and signing owner for recovery.
    pub fn retain_workflow_spec<Spec: ApplicationWorkflowSpec<Schema = P::Schema>>(
        self,
        workflow: WorthQueryInstalledApplicationWorkflowSpec<P::Schema, Spec>,
        authentication: WorthQueryAuthenticationEventSigningOwner<P::Schema>,
    ) -> Result<Self, HomeWorkflowBindingRefused<P, Spec>> {
        self.home
            .retain_workflow_spec(workflow, authentication)
            .map(|home| Self { home })
            .map_err(HomeWorkflowBindingRefused)
    }

    pub fn workflow_vocabulary<Spec: ApplicationWorkflowSpec<Schema = P::Schema>>(
        &self,
    ) -> Option<WorthQueryWorkflowVocabulary<'_, P::Schema, Spec>> {
        self.home.workflow_vocabulary()
    }

    /// The installed workflow spec this Home retained, when one is registered.
    pub fn retained_workflow_spec<Spec: ApplicationWorkflowSpec<Schema = P::Schema>>(
        &self,
    ) -> Option<&WorthQueryInstalledApplicationWorkflowSpec<P::Schema, Spec>> {
        self.home.retained_workflow_spec()
    }
}

#[must_use = "recover the original Home and workflow attachment from this refusal"]
pub struct HomeWorkflowBindingRefused<P, Spec>(
    WorthQueryWorkflowHomeBindingRefused<P::Schema, Spec, P>,
)
where
    P: InstallableProgram,
    Spec: ApplicationWorkflowSpec<Schema = P::Schema>;

impl<P, Spec> HomeWorkflowBindingRefused<P, Spec>
where
    P: InstallableProgram,
    Spec: ApplicationWorkflowSpec<Schema = P::Schema>,
{
    pub fn denial(&self) -> &WorthQueryWorkflowRuntimeBindingDenial {
        self.0.denial()
    }

    pub fn into_parts(
        self,
    ) -> (
        Home<P>,
        WorthQueryInstalledApplicationWorkflowSpec<P::Schema, Spec>,
        WorthQueryAuthenticationEventSigningOwner<P::Schema>,
        WorthQueryWorkflowRuntimeBindingDenial,
    ) {
        let (home, workflow, authentication, denial) = self.0.into_parts();
        (Home { home }, workflow, authentication, denial)
    }
}

impl<P, Spec> std::fmt::Debug for HomeWorkflowBindingRefused<P, Spec>
where
    P: InstallableProgram,
    Spec: ApplicationWorkflowSpec<Schema = P::Schema>,
{
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(formatter)
    }
}

worth_query_admission::query_denial_report!(
    impl [P: InstallableProgram + 'static, Spec: ApplicationWorkflowSpec<Schema = P::Schema> + 'static]
    HomeWorkflowBindingRefused<P, Spec>,
    "query.host.program-home.workflow-binding", "The Home could not bind the workflow.",
    match { Self(cause) => (from cause) }
);
