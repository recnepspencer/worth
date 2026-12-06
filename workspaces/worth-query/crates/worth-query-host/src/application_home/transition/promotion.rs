//! Original steps and guarded binding consume one planned transition.
use super::{
    planning::{PlannedHomeProgramTransition, PlannedHomeProgramTransitionOrigin as Origin},
    preparation::ReadmittedHomeProgramTransition,
    refusal::*,
    source_attachment::BoundHomeProgramTransition,
    step_execution::HomeProgramTransitionSteps,
};
use worth_query_declaration::facade::application_schema::ApplicationSchemaComposition;
use worth_query_execution::facade::application_contribution::WorthQueryBootstrapAdvancementPhase;
use worth_store_application::ApplicationHomeTransitionIntentOutcome;
use WorthQueryHomeProgramTransitionDenial as Denial;
use WorthQueryHomeProgramTransitionOpenRefused as Refused;
impl<A: ApplicationSchemaComposition, AP, B: ApplicationSchemaComposition, BP>
    PlannedHomeProgramTransition<A, AP, B, BP>
{
    #[inline(never)]
    pub(super) fn perform(
        self,
        phase: &WorthQueryBootstrapAdvancementPhase<'_>,
    ) -> Result<BoundHomeProgramTransition<B, BP>, Refused<A, AP, B, BP>> {
        let Self {
            owners,
            binding,
            plan,
            origin,
            mut signal_handoff,
            resources,
            principal_registry,
        } = self;
        let ReadmittedHomeProgramTransition {
            before,
            target,
            mut home,
            source,
        } = *owners;
        let request = phase.execution_request();
        let steps = HomeProgramTransitionSteps::new(plan, signal_handoff.take_publication());
        let performed = (|| {
            let resuming = matches!(&origin, Origin::Resumed { .. });
            let registry = principal_registry
                .map(|migration| {
                    super::principal_registry::RegistryImport::open(
                        migration, &mut home, &request, resuming,
                    )
                })
                .transpose()?;
            let global = registry.as_ref().map(|import| import.application.clone());
            // B's managed Sources are prepared through A's companion while
            // the positioned steps commit under B's contracts.
            let sources = target
                .attach_home_transition_sources(&before)
                .map_err(Denial::Author)?;
            // Resumed original roots stay pinned until the binding has finished.
            let _catalogs = match origin {
                Origin::Fresh(reserved) => {
                    publish_intent(&mut home, reserved, binding, &request)?;
                    if let Some(import) = registry {
                        import.publish(&request, false, true)?;
                    }
                    super::publication::publish(
                        &mut home, &target, &before, steps, resources, &request,
                    )?;
                    None
                }
                Origin::Resumed {
                    recomputed,
                    catalogs,
                } => {
                    drop(binding);
                    super::resumption::resume(
                        &mut home,
                        &target,
                        &before,
                        steps,
                        &recomputed,
                        registry,
                        resources,
                        &request,
                    )?;
                    Some(catalogs)
                }
            };
            drop(sources);
            let final_source = home
                .world()
                .observation_port()
                .observe_root_product_branch()
                .map_err(Denial::Observation)?;
            let receipt = home
                .finish_home_program_transition(&final_source, target.native_contracts(), &request)
                .map_err(Denial::Binding)?;
            let installation = home
                .home_program_transition_installation_binding()
                .map_err(Denial::Intent)?
                .ok_or(Denial::InvalidPlan)?;
            Ok((receipt, installation, global))
        })();
        let (receipt, installation, global) = match performed {
            Ok(parts) => parts,
            Err(cause) => return Err(Refused::staged_transition(before, target, home, cause)),
        };
        let after = match target.finish_home_program_transition(
            home.relational().runtime(),
            receipt,
            installation,
        ) {
            Ok(after) => after,
            Err(successor) => return Err(Refused::promotion(before, successor, home)),
        };
        drop((before, source));
        Ok(BoundHomeProgramTransition {
            after,
            home,
            signal_handoff,
            global,
        })
    }
}

/// Stage and durably publish the original intent before its first step.
fn publish_intent(
    home: &mut super::super::runtime::DirectoryHome,
    reserved: worth_store_application::ReservedApplicationHomeTransitionPlan,
    binding: super::preparation::SuccessorBinding,
    request: &worth_execution::ExecutionRequest<'_, '_>,
) -> Result<(), Denial> {
    home.stage_home_program_transition_intent(reserved, binding, request)
        .map_err(Denial::Intent)?;
    loop {
        request.consult().map_err(Denial::Request)?;
        match home
            .advance_home_program_transition_intent(request)
            .map_err(Denial::Intent)?
        {
            ApplicationHomeTransitionIntentOutcome::Committed => return Ok(()),
            ApplicationHomeTransitionIntentOutcome::Pending => std::thread::yield_now(),
            outcome @ (ApplicationHomeTransitionIntentOutcome::Refused(_)
            | ApplicationHomeTransitionIntentOutcome::Unresolved
            | ApplicationHomeTransitionIntentOutcome::SourceMismatch) => {
                return Err(Denial::IntentOutcome(outcome))
            }
        }
    }
}
