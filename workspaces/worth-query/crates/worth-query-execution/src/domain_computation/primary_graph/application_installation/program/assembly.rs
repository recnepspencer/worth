//! Assemble the one admitted program roster and native runtime into its installed owner.
use super::super::program_admission::WorthQueryAdmittedProgramSupport;
use super::super::WorthQueryApplicationPreparationDenial;
use super::supported_program::WorthQuerySupportedProgramRecord;
use super::{
    WorthQueryApplicationProgramRoots, WorthQueryApplicationProgramRoster,
    WorthQueryProgramApplicationRuntime,
};
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime;
use crate::equality_type_id::EqualityTypeId as TypeId;
use worth_query_declaration::facade::application_program::{
    ApplicationProgramDefinition, ApplicationProgramOutputsShape, ValidatedApplicationProgram,
};
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductRuntimeInternalPort as _;
use worth_query_installation::facade::{
    install_rostered_application_program, WorthQueryInstalledApplicationProgram,
    WorthQueryInstalledApplicationSchema, WorthQueryProgramSupportAdmission,
};

pub(in crate::domain_computation::primary_graph) struct ProgramAssemblyRefused<Schema, Program> {
    #[allow(
        dead_code,
        reason = "The typed diagnostic or custody payload stays owned through return and Drop; this owner does not inspect it"
    )]
    pub(in crate::domain_computation::primary_graph) runtime:
        WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    #[allow(
        dead_code,
        reason = "The typed diagnostic or custody payload stays owned through return and Drop; this owner does not inspect it"
    )]
    pub(in crate::domain_computation::primary_graph) admitted: Option<(
        WorthQueryInstalledApplicationProgram<Schema, Program>,
        Vec<WorthQuerySupportedProgramRecord>,
    )>,
    pub(in crate::domain_computation::primary_graph) cause: WorthQueryApplicationPreparationDenial,
}

pub(in crate::domain_computation::primary_graph) fn assemble<Schema, Program>(
    runtime: WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    admitted: Option<(
        WorthQueryInstalledApplicationProgram<Schema, Program>,
        Vec<WorthQuerySupportedProgramRecord>,
    )>,
) -> Result<
    WorthQueryProgramApplicationRuntime<Schema, Program>,
    WorthQueryApplicationPreparationDenial,
>
where
    Schema: worth_query_declaration::facade::application_schema::ApplicationSchema,
    Program: ApplicationProgramDefinition<Schema> + 'static,
    Program::Outputs:
        ApplicationProgramOutputsShape<Schema> + WorthQueryApplicationProgramRoots<Schema>,
{
    assemble_owning(runtime, admitted).map_err(|refused| refused.cause)
}

pub(in crate::domain_computation::primary_graph) fn assemble_owning<Schema, Program>(
    mut runtime: WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    admitted: Option<(
        WorthQueryInstalledApplicationProgram<Schema, Program>,
        Vec<WorthQuerySupportedProgramRecord>,
    )>,
) -> Result<
    WorthQueryProgramApplicationRuntime<Schema, Program>,
    ProgramAssemblyRefused<Schema, Program>,
>
where
    Schema: worth_query_declaration::facade::application_schema::ApplicationSchema,
    Program: ApplicationProgramDefinition<Schema> + 'static,
    Program::Outputs:
        ApplicationProgramOutputsShape<Schema> + WorthQueryApplicationProgramRoots<Schema>,
{
    let (installed, supported) = match admitted {
        Some(admitted) => admitted,
        None => {
            return Err(ProgramAssemblyRefused {
                runtime,
                admitted: None,
                cause: WorthQueryApplicationPreparationDenial::ProgramAdmissionIncomplete,
            })
        }
    };
    macro_rules! retain_on_refusal {
        ($operation:expr) => {
            match $operation {
                Ok(value) => value,
                Err(cause) => {
                    return Err(ProgramAssemblyRefused {
                        runtime,
                        admitted: Some((installed, supported)),
                        cause,
                    })
                }
            }
        };
    }
    if runtime.inner.program_support.is_none() {
        return Err(ProgramAssemblyRefused {
            runtime,
            admitted: Some((installed, supported)),
            cause: WorthQueryApplicationPreparationDenial::ProgramAdmissionIncomplete,
        });
    }
    if let Some(support) = runtime.inner.program_support.as_mut() {
        use crate::domain_computation::primary_graph::product_operation::program_adoption::authorization::admit_program;
        support
            .adoption_admissions
            .insert(*installed.revision(), Box::new(admit_program::<Schema, Program> as crate::domain_computation::primary_graph::product_operation::program_adoption::authorization::ProgramAdoptionAdmission<Schema>));
        for record in &supported {
            support.adoption_admissions.insert(
                *record.revision(),
                Box::new(record.adoption_admission::<Schema>()),
            );
        }
    }
    if !runtime
        .inner
        .runtime
        .product_runtime_ref()
        .is_directory_home()
    {
        retain_on_refusal!(super::conditional::validate_conditional_actions(
            installed.actions(),
            runtime.inner.installed_conditionals.operation_types()
        ));
    }
    let mut seen_action_bindings = std::collections::HashSet::new();
    let action_bindings = installed
        .actions()
        .iter()
        .filter_map(|action| action.ordinary_mutation_binding_type())
        .map(TypeId::from)
        .filter(|binding| seen_action_bindings.insert(*binding))
        .collect::<Vec<_>>();
    runtime.inner.program_required_operations.extend(
        installed
            .actions()
            .iter()
            .map(|action| TypeId::from(action.operation_type())),
    );
    let inner = &mut *runtime.inner;
    inner.program_required_operations.extend(
        inner
            .installed_schema
            .installed_mutation_binding_inventory()
            .filter(|binding| action_bindings.contains(&TypeId::from(binding.binding_type())))
            .map(|binding| TypeId::from(binding.operation_type())),
    );
    runtime
        .inner
        .program_required_bindings
        .extend(action_bindings.iter().copied());
    let output_source_bindings = super::output_roots::required_output_bindings::<
        Schema,
        Program::Outputs,
    >(installed.actions());
    retain_on_refusal!(require_rostered_binding_membership(
        &runtime,
        &installed,
        &output_source_bindings
    ));
    runtime
        .inner
        .program_required_bindings
        .extend(output_source_bindings.iter().copied());
    let installed = std::sync::Arc::new(installed);
    let initial = std::sync::Arc::new(WorthQuerySupportedProgramRecord::installed(
        std::sync::Arc::clone(&installed),
        &output_source_bindings,
        &Program::Outputs::root_graph_types()
            .into_iter()
            .map(TypeId::from)
            .collect::<Vec<_>>(),
    ));
    let supported: Box<[_]> = supported.into_iter().map(std::sync::Arc::new).collect();
    runtime
        .inner.program_support
        .as_mut()
        .expect("program support was admitted before consuming installed program meaning")
        .complete_native_installation(
            std::iter::once(std::sync::Arc::clone(&initial))
                .chain(supported.iter().cloned())
                .map(|record| record as std::sync::Arc<dyn worth_query_execution_attempt::facade::ports::SupportedProgramRecordPort>)
                .collect(),
        );
    Ok(WorthQueryProgramApplicationRuntime {
        backing: std::sync::Arc::new(super::program_runtime::WorthQueryProgramRuntimeBacking {
            view_of: None,
            workflow: None,
            runtime: Some(runtime),
            program: installed,
            connection_types: Program::Outputs::connection_types()
                .into_iter()
                .map(TypeId::from)
                .collect(),
            initial,
            supported,
        }),
    })
}

/// Admits the complete roster, then installs every rostered program against it.
///
/// Admission closes before any program is installed, so nothing is ever
/// installed against a roster that is still growing.
pub(in crate::domain_computation::primary_graph) fn admit_program_roster<Schema, Program>(
    program: ValidatedApplicationProgram<Schema, Program>,
    roster: WorthQueryApplicationProgramRoster<'_, Schema>,
    installed_schema: &WorthQueryInstalledApplicationSchema<Schema>,
) -> Result<
    (
        WorthQueryAdmittedProgramSupport<Schema>,
        WorthQueryInstalledApplicationProgram<Schema, Program>,
        Vec<WorthQuerySupportedProgramRecord>,
    ),
    WorthQueryApplicationPreparationDenial,
>
where
    Schema: worth_query_declaration::facade::application_schema::ApplicationSchema,
    Program: ApplicationProgramDefinition<Schema> + 'static,
{
    let admission = WorthQueryProgramSupportAdmission::for_installed_schema(installed_schema)
        .support(&program)
        .map_err(program_support_denied)?;
    let closed = roster
        .admit_all(admission)
        .map_err(program_support_denied)?
        .close()
        .map_err(program_support_denied)?;
    let supported = roster
        .install_all(installed_schema, &closed)
        .map_err(program_support_denied)?;
    let initial_revision = *program.revision();
    let installed = install_rostered_application_program(program, installed_schema, &closed)
        .map_err(program_support_denied)?;
    let mut features = Vec::new();
    let mut input_programs = Vec::new();
    super::super::program_admission::input_capture::ProgramInputPorts::append(
        &mut features,
        &mut input_programs,
        installed.features(),
        installed.connections(),
    );
    for record in &supported {
        super::super::program_admission::input_capture::ProgramInputPorts::append(
            &mut features,
            &mut input_programs,
            record.installed.features(),
            record.installed.connections(),
        );
    }
    Ok((
        WorthQueryAdmittedProgramSupport {
            roster: std::sync::Arc::new(closed),
            initial_revision,
            features,
            input_programs,
        },
        installed,
        supported,
    ))
}

/// Requires that every installed binding demanding a program is answered by the
/// roster as a whole: an action of some rostered program, or an output source.
fn require_rostered_binding_membership<Schema, Program>(
    runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    installed: &WorthQueryInstalledApplicationProgram<Schema, Program>,
    output_source_bindings: &[TypeId],
) -> Result<(), WorthQueryApplicationPreparationDenial>
where
    Schema: worth_query_declaration::facade::application_schema::ApplicationSchema,
{
    let mut answered = output_source_bindings
        .iter()
        .copied()
        .map(TypeId::into_external)
        .collect::<std::collections::HashSet<_>>();
    if let Some(support) = runtime.installed_program_support() {
        answered.extend(
            runtime
                .installed_schema()
                .installed_mutation_binding_inventory()
                .filter(|binding| support.declares_mutation_binding(binding.binding_type().into()))
                .map(|binding| binding.binding_type()),
        );
    }
    worth_query_installation::facade::require_complete_program_binding_membership(
        installed,
        runtime.installed_schema(),
        &answered,
    )
    .map_err(WorthQueryApplicationPreparationDenial::Program)
}

fn program_support_denied(
    denial: worth_query_installation::facade::WorthQueryProgramSupportDenial,
) -> WorthQueryApplicationPreparationDenial {
    WorthQueryApplicationPreparationDenial::Program(denial.into())
}
