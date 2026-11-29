//! Capability command capture and advancement use the same original actor.
use super::*;
use worth_query_declaration::facade::{
    application_operation::ApplicationEncodedInput,
    application_schema::{
        ApplicationIdentityScalarValueBinding, ApplicationPrincipalBindingRef,
        ApplicationStructuredValueBinding,
    },
};
use worth_query_execution::facade::primary_graph::{
    WorthQueryAuthenticatedPrincipal, WorthQueryPrincipalResolutionDenial,
    WorthQueryPrincipalResolutionMode, WorthQueryProductBranchAdmissionDenial,
    WorthQuerySelectedProductOperation,
};
use worth_query_execution::publication_boundary::{
    capability_command::WorthQueryCommandPrincipalPin,
    operation_input_capture::WorthQueryOperationInputCaptureDenial, program_publication_access,
};
use worth_query_installation::facade::WorthQueryPrincipalBindingInstallationDenial;

pub(super) enum CommandPrincipalDenial {
    ExecutionRequest(WorthQueryAdvancementDenial),
    ProgramMismatch,
    PrincipalBindingInstallation(WorthQueryPrincipalBindingInstallationDenial),
    ProductSelection(WorthQueryProductBranchAdmissionDenial),
    PrincipalResolution(WorthQueryPrincipalResolutionDenial),
    PrincipalMismatch,
    InputCapture(WorthQueryOperationInputCaptureDenial),
}

macro_rules! command_principal_denial {
    ($denial:ident) => {
        impl<D> From<CommandPrincipalDenial> for $denial<D> {
            fn from(cause: CommandPrincipalDenial) -> Self {
                match cause {
                    CommandPrincipalDenial::ExecutionRequest(cause) => {
                        Self::ExecutionRequest(cause)
                    }
                    CommandPrincipalDenial::ProgramMismatch => Self::ProgramMismatch,
                    CommandPrincipalDenial::PrincipalBindingInstallation(cause) => {
                        Self::PrincipalBindingInstallation(cause)
                    }
                    CommandPrincipalDenial::ProductSelection(cause) => {
                        Self::ProductSelection(cause)
                    }
                    CommandPrincipalDenial::PrincipalResolution(cause) => {
                        Self::PrincipalResolution(cause)
                    }
                    CommandPrincipalDenial::PrincipalMismatch => Self::PrincipalMismatch,
                    CommandPrincipalDenial::InputCapture(cause) => Self::InputCapture(cause),
                }
            }
        }
    };
}
pub(super) use command_principal_denial;

impl<'application, S: ApplicationSchema> WorthQueryApplicationRequest<'application, '_, '_, S> {
    pub(super) fn capture_capability_command_input<P, PB, M, Actor, Identity, IB, InputBinding>(
        &self,
        program: &WorthQueryProgramApplicationRuntime<S, P>,
        principal: ApplicationPrincipalBindingRef<S, PB, M, Actor, Identity, IB>,
        input: &InputBinding::Value,
    ) -> Result<
        (
            ApplicationEncodedInput<InputBinding>,
            WorthQueryCommandPrincipalPin,
        ),
        CommandPrincipalDenial,
    >
    where
        P: ApplicationProgramDefinition<S>,
        IB: ApplicationIdentityScalarValueBinding<Value = Identity>,
        Identity: 'static,
        InputBinding: ApplicationStructuredValueBinding,
        InputBinding::Value: Clone + serde::Serialize + Send + Sync,
    {
        use CommandPrincipalDenial as Denial;
        let publication = program_publication_access();
        self.application
            .with_application_advancement(self.scope, |phase| {
                if !std::ptr::eq(program.runtime(), self.application) {
                    return Err(Denial::ProgramMismatch);
                }
                let (_selected, principal) =
                    self.resolve_capability_command_principal(&phase, principal, None)?;
                let encoded = self
                    .application
                    .capture_operation_input_in_advancement::<InputBinding>(
                        &phase,
                        &publication,
                        self.scope,
                        input,
                    )
                    .map_err(Denial::InputCapture)?;
                Ok((encoded, principal.command_principal_pin(&publication)))
            })
            .map_err(Denial::ExecutionRequest)?
    }

    pub(super) fn resolve_capability_command_principal<PB, M, Actor, Identity, IB>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        principal: ApplicationPrincipalBindingRef<S, PB, M, Actor, Identity, IB>,
        original: Option<&WorthQueryCommandPrincipalPin>,
    ) -> Result<
        (
            WorthQuerySelectedProductOperation<'application, S>,
            WorthQueryAuthenticatedPrincipal<S, Actor, Identity>,
        ),
        CommandPrincipalDenial,
    >
    where
        IB: ApplicationIdentityScalarValueBinding<Value = Identity>,
        Identity: 'static,
    {
        use CommandPrincipalDenial as Denial;
        let binding = self
            .application
            .installed_schema()
            .principal_binding(principal)
            .map_err(Denial::PrincipalBindingInstallation)?;
        let selected = self
            .application
            .on_branch(self.branch)
            .select(phase)
            .map_err(Denial::ProductSelection)?;
        let principal = selected
            .resolve_authenticated_principal(
                phase,
                &binding,
                self.principal,
                self.scope,
                WorthQueryPrincipalResolutionMode::Ordinary,
            )
            .map_err(Denial::PrincipalResolution)?;
        if original.is_some_and(|original| {
            !principal.matches_command_principal(&program_publication_access(), original)
        }) {
            return Err(Denial::PrincipalMismatch);
        }
        Ok((selected, principal))
    }
}
