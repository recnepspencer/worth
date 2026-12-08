//! Admission returns its original owners before origin-specific composition.
use super::*;

pub(in crate::application_home) struct DirectoryOpening<'authoring, Schema: ApplicationSchemaComposition, Program> {
    pub(in crate::application_home) query: PreparedHomeNativeMeaning<Schema, Program>,
    pub(in crate::application_home) home: UnsharedReadmittedApplicationHome,
    pub(in crate::application_home) serving: HomeServing<'authoring, Schema>,
    pub(in crate::application_home) observation: ApplicationHomeOpeningObservation,
    pub(in crate::application_home) initial_state: Box<dyn FnOnce(
        &WorthQueryBootstrapAdvancementPhase<'_>,
        &mut worth_query_execution::facade::primary_graph::WorthQueryPrimaryGraphBootstrap<Schema>,
        &worth_query_installation::facade::WorthQueryInstalledApplicationSchema<Schema>,
    ) -> Result<(), worth_query_execution::facade::primary_graph::WorthQueryPrimaryGraphInstallationDenial> + 'authoring>,
}
#[inline(never)]
pub(super) fn prepare_directory<'authoring, Schema, Program>(
    request_inputs: WorthQueryApplicationHomeRequest<'authoring, Schema, Program>,
    phase: &WorthQueryBootstrapAdvancementPhase<'_>,
) -> Result<
    DirectoryOpening<'authoring, Schema, Program>,
    WorthQueryApplicationHomeOpenRefused<Schema, Program>,
>
where
    Schema: ApplicationSchemaComposition,
    Program: ApplicationProgramDefinition<Schema> + 'static,
    Program::Outputs:
        ApplicationProgramOutputsShape<Schema> + WorthQueryApplicationProgramRoots<Schema>,
    Program::Contributions: WorthQueryApplicationContributionTuple<Schema>,
{
    use OpenFailure as Phase;
    use WorthQueryApplicationHomeOpenRefused as Refused;
    let WorthQueryApplicationHomeLocation::Directory(location) = request_inputs.location else {
        unreachable!("directory preparation follows the closed location choice")
    };
    let query = prepare_home_program(
        request_inputs.program,
        request_inputs.roster,
        request_inputs.declaration,
        request_inputs.configuration,
        request_inputs.build,
        request_inputs.limits,
        request_inputs.authorization_time_source,
    )
    .map_err(|cause| Refused::from_phase(Phase::Preparation(cause)))?;
    let binding = match query.admitted_home_binding() {
        Ok(binding) => binding,
        Err(cause) => return Err(Refused::from_phase(Phase::Binding { query, cause })),
    };
    let request = phase.execution_request();
    let mut physical = ApplicationHomeRequest::new(
        location,
        query.home_relational_definition(),
        binding,
        request_inputs.build,
    )
    .with_commit_durability(request_inputs.commit_durability)
    .with_storage_budget(request_inputs.storage_budget)
    .with_wal_group_commit_policy(request_inputs.wal_group_commit_policy);
    let observation = request_inputs
        .opening_control
        .as_ref()
        .map(|control| control.observation())
        .unwrap_or_default();
    if let Some(control) = request_inputs.opening_control {
        physical = physical.with_opening_control_for_test(control);
    }
    let home = match recover_home(physical, &request).and_then(|home| admit_home(home, &request)) {
        Ok(home) => home,
        Err(cause) => return Err(Refused::from_phase(Phase::Physical { query, cause })),
    };
    observation.arrive_for_test(
        ApplicationHomeOpeningStage::NativeReadmission,
        ApplicationHomeOpeningEdge::Before,
    );
    let (query, home) = readmit_native(phase, query, home)?;
    observation.arrive_for_test(
        ApplicationHomeOpeningStage::NativeReadmission,
        ApplicationHomeOpeningEdge::After,
    );
    Ok(DirectoryOpening {
        query,
        home,
        serving: HomeServing {
            kms_provider: request_inputs.kms_provider,
            checkpoint_limits: request_inputs.checkpoint_limits,
            branch_authorization: request_inputs.branch_authorization,
            fork_authorization: request_inputs.fork_authorization,
            external_effect_transport: request_inputs.external_effect_transport,
            global_initial_state: request_inputs.global_initial_state,
        },
        observation,
        initial_state: request_inputs.initial_state,
    })
}

#[inline(never)]
pub(in crate::application_home) fn readmit_native<Schema, Program>(
    phase: &WorthQueryBootstrapAdvancementPhase<'_>,
    query: PreparedHomeApplication<Schema, Program>,
    home: worth_proof::HomeAdmitted<AdmittedApplicationHome>,
) -> Result<
    (
        PreparedHomeNativeMeaning<Schema, Program>,
        UnsharedReadmittedApplicationHome,
    ),
    WorthQueryApplicationHomeOpenRefused<Schema, Program>,
>
where
    Schema: ApplicationSchemaComposition,
    Program: ApplicationProgramDefinition<Schema> + 'static,
    Program::Outputs:
        ApplicationProgramOutputsShape<Schema> + WorthQueryApplicationProgramRoots<Schema>,
    Program::Contributions: WorthQueryApplicationContributionTuple<Schema>,
{
    use OpenFailure as Phase;
    use WorthQueryApplicationHomeOpenRefused as Refused;
    let request = phase.execution_request();
    let mut home = match attach_relational(home, &request) {
        Ok(home) => home,
        Err(home) => {
            return Err(Refused::from_phase(Phase::RelationalAttachment {
                query,
                home,
            }));
        }
    };
    // Store chooses the identity bound for the open it admitted.
    let installed = match home.prepare_native_schema_for_home(&request) {
        Ok(ApplicationHomeNativeSchemaPreparation::Fresh {
            native,
            initialization,
        }) => query.initialize_home_native_schema(phase, native, initialization),
        Ok(ApplicationHomeNativeSchemaPreparation::Existing {
            native,
            source,
            identities,
            installation,
        }) => query.prepare_home_native_receiver_schema(
            phase,
            native,
            source,
            identities.maximum_kind(),
            identities.maximum_aspect(),
            installation,
        ),
        Err(cause) => {
            return Err(Refused::from_phase(Phase::NativePreparation {
                query,
                home,
                cause,
            }));
        }
    };
    let query = match installed {
        Ok(query) => query,
        Err(query) => {
            return Err(Refused::from_phase(Phase::NativeInstallation {
                query,
                home,
            }));
        }
    };
    let home = match home.readmit(query.home_initial_schema_receipt(), &request) {
        Ok(home) => home.consume(|home| home),
        Err(home) => {
            return Err(Refused::from_phase(Phase::NativeReadmission {
                query,
                home,
            }));
        }
    };
    Ok((query, home))
}
