//! Application program, desktop temporal contribution installation, and Home helpers.

mod opening;
mod runtime_ops;
pub use opening::*;
pub(super) use opening::{reminder_configuration, try_open_scheduled_home};
pub use runtime_ops::{
    mutate_reminder, mutate_reminder_returning_change, read_reminders, unique_temp_dir,
};

use std::{marker::PhantomData, sync::Arc};
use worth_query_decl::facade::{
    application_program::{
        ApplicationActionDelivery, ApplicationFeature, ApplicationFeatureInputLeaf,
        ApplicationFeatureSpec, ApplicationNoOutputGraph, ApplicationProgramAuthoring,
        ApplicationProgramDefinition, ApplicationProgramIdentity, ApplicationProgramOutputs,
        ApplicationRuleLeaf, ApplicationSourceCompletion, ValidatedApplicationProgram,
    },
    application_query::ApplicationQueryParameterSet,
    application_schema::{ApplicationSchema, ErasedApplicationSchemaDeclaration},
};
use worth_query_host::facade::{
    application_contribution::{
        WorthQueryApplicationConditionalBinding, WorthQueryApplicationConditionalPackageContract,
        WorthQueryApplicationConditionalProducerAccess, WorthQueryApplicationContribution,
        WorthQueryApplicationContributionContracts, WorthQueryApplicationContributionSetup,
        WorthQueryOutputReadinessContractDenial,
    },
    domain, primary_graph,
    temporal_contribution::WorthQueryDesktopTemporalInstallationDenial,
    temporal_contribution::{
        install_desktop_temporal_clock_operation, WorthQueryAlwaysReadyTemporalPredicate,
        WorthQueryDesktopClockSource, WorthQueryDesktopTemporalBindingSpec,
        WorthQueryInstalledDesktopTemporalClock,
    },
    WorthQueryApplicationHome,
};

use super::{adapters::*, schema::*};

pub type ReminderHome<Schedule = DefaultSchedule> =
    WorthQueryApplicationHome<DesktopReminderSchema, DesktopReminderProgram<Schedule>>;

type ReminderDefinition = domain::WorthQueryDomainOperationDefinition<
    DesktopReminderDomain,
    DesktopReminderOperation,
    DesktopReminderFamily,
>;

pub trait ReminderSchedule: 'static {
    type Clock: domain::WorthQueryNamedClock;
    const USE_PROJECTED_INTERVAL: bool = false;

    fn definition(
        declaration: &ErasedApplicationSchemaDeclaration,
    ) -> Result<ReminderDefinition, WorthQueryOutputReadinessContractDenial>;
}

pub struct DefaultSchedule;
impl ReminderSchedule for DefaultSchedule {
    type Clock = DesktopReminderClock;
    const USE_PROJECTED_INTERVAL: bool = true;

    fn definition(
        declaration: &ErasedApplicationSchemaDeclaration,
    ) -> Result<ReminderDefinition, WorthQueryOutputReadinessContractDenial> {
        desktop_node_spec().operation_definition(declaration)
    }
}

pub struct DesktopReminderProgram<Schedule>(PhantomData<fn() -> Schedule>);
pub struct DesktopReminderFeature;
pub struct MutateReminderCompletion;
impl ApplicationActionDelivery<DesktopReminderSchema, MutateReminderBinding>
    for MutateReminderCompletion
{
    type Mode = ApplicationSourceCompletion;
    const IDENTITY: &'static str = "worth.query.court.desktop-reminder.mutate-completion.v1";
}
impl ApplicationFeature<DesktopReminderSchema> for DesktopReminderFeature {
    type Inputs = ApplicationFeatureInputLeaf;
    const IDENTITY: &'static str = "worth.query.court.desktop-reminder.feature.v1";
}
impl<Schedule: ReminderSchedule> ApplicationProgramDefinition<DesktopReminderSchema>
    for DesktopReminderProgram<Schedule>
{
    type Contributions = (DesktopReminderContribution<Schedule>,);
    type Outputs = ApplicationProgramOutputs<ApplicationNoOutputGraph>;
    type Rules = ApplicationRuleLeaf;
    const IDENTITY: ApplicationProgramIdentity =
        ApplicationProgramIdentity::new("worth.query.court.desktop-reminder.program.v1");

    fn feature_specs() -> Vec<ApplicationFeatureSpec> {
        vec![
            ApplicationFeatureSpec::root::<DesktopReminderSchema, DesktopReminderFeature>()
                .conditional_operation::<FireReminder>()
                .action::<MutateReminderBinding, MutateReminderCompletion>()
                .finish_action()
                .finish(),
        ]
    }
}

fn validated_program<Schedule: ReminderSchedule>(
) -> ValidatedApplicationProgram<DesktopReminderSchema, DesktopReminderProgram<Schedule>> {
    ApplicationProgramAuthoring::<DesktopReminderSchema, DesktopReminderProgram<Schedule>>::begin()
        .validated_program()
        .expect("desktop reminder program validates")
}

pub struct DesktopReminderConfig<Clock> {
    pub clock_source: WorthQueryDesktopClockSource<Clock>,
    pub fire_log: ReminderFireLog,
    pub auth: AuthControl,
    pub controls: InvokerControls,
    pub use_mismatched_due_field: bool,
    pub max_due_wakes_per_observation: Option<usize>,
}

pub type InstalledDesktopReminder<Clock = DesktopReminderClock> =
    WorthQueryInstalledDesktopTemporalClock<DesktopReminderSchema, DesktopReminderNode, Clock>;

struct DesktopReminderConditional<Schedule>(PhantomData<fn() -> Schedule>);
impl<Schedule: ReminderSchedule> WorthQueryApplicationConditionalBinding<DesktopReminderSchema>
    for DesktopReminderConditional<Schedule>
{
    type Configuration = DesktopReminderConfig<Schedule::Clock>;
    type Installed = InstalledDesktopReminder<Schedule::Clock>;
    type Operation = FireReminder;
    const IDENTITY: &'static str = "worth.query.court.desktop-reminder.conditional.v1";
    const REQUIRED_PRODUCERS: &'static [&'static str] = &[];

    fn package_contract(
        declaration: &ErasedApplicationSchemaDeclaration,
    ) -> Result<
        WorthQueryApplicationConditionalPackageContract,
        WorthQueryOutputReadinessContractDenial,
    > {
        let definition = Schedule::definition(declaration)?;
        let binding = reminder_binding(&definition);
        Ok(WorthQueryApplicationConditionalPackageContract::new(
            definition.into_portable(),
            binding.portable().clone(),
            DesktopReminderNode::reference().node_identity(),
        ))
    }

    fn install(
        config: Self::Configuration,
        _: &WorthQueryApplicationConditionalProducerAccess<'_, DesktopReminderSchema>,
        installation: &mut primary_graph::WorthQueryConditionalApplicationRuntimeInstallation<
            DesktopReminderSchema,
        >,
    ) -> Result<Self::Installed, primary_graph::WorthQueryConditionalRuntimeInstallationDenial>
    {
        let declaration = DesktopReminderSchema::declaration().unwrap();
        let definition =
            Schedule::definition(declaration.erased()).expect("desktop temporal node spec binds");
        let conditional_binding = reminder_binding(&definition);
        let adapter = Arc::new(admit_local_adapter(installation.installed_schema()));
        let due_field = if config.use_mismatched_due_field {
            interval_field()
        } else {
            due_field()
        };
        let temporal = install_desktop_temporal_clock_operation(
            installation,
            WorthQueryDesktopTemporalBindingSpec {
                operation: FireReminder::reference(),
                conditional_binding,
                node: DesktopReminderNode::reference(),
                predicate: WorthQueryAlwaysReadyTemporalPredicate,
                clock_source: config.clock_source,
                parameters: ApplicationQueryParameterSet::new(),
                projector: ReminderProjector {
                    row_interval_policy: Schedule::USE_PROJECTED_INTERVAL.then_some((
                        config.controls.interval_anchor.unwrap_or(
                            worth_query_decl::facade::conditional::IntervalAnchor::Registration,
                        ),
                        config.controls.missed_tick.unwrap_or(
                            worth_query_decl::facade::conditional::MissedTickPolicy::CatchUpAll,
                        ),
                    )),
                },
                bounds: domain::WorthQueryTemporalIntentBounds::new(
                    8,
                    16,
                    config.max_due_wakes_per_observation.unwrap_or(8),
                )
                .unwrap(),
                principal_binding: ReminderPrincipalBinding::reference(),
                principal_source: DesktopPrincipalSource {
                    adapter,
                    auth: config.auth.clone(),
                },
                scope_field: identity_field(),
                scope_value: "hub".to_owned(),
                invoker: ReminderInvoker {
                    fire_log: config.fire_log.clone(),
                    controls: config.controls.clone(),
                },
                identity_field: identity_field(),
                revision_field: revision_field(),
                lifecycle_field: lifecycle_field(),
                active_lifecycle: "active".to_owned(),
                completed_lifecycle: "completed".to_owned(),
                due_field: primary_graph::WorthQueryTemporalDueField::new(due_field),
                authorization: primary_graph::WorthQueryPublicTemporalOperationAuthorization,
                query_authorization: primary_graph::WorthQueryPublicTemporalQueryAuthorization,
                _marker: PhantomData::<
                    fn() -> (
                        Schedule::Clock,
                        ReminderTargetsReadBinding,
                        ReminderIntent,
                        ReminderIntent,
                    ),
                >,
            },
        )
        .map_err(|denial| match denial {
            WorthQueryDesktopTemporalInstallationDenial::RuntimeInstallation(denial) => denial,
            WorthQueryDesktopTemporalInstallationDenial::ConditionalOperation(denial)
                if denial.kind() == domain::WorthQueryConditionalApplicationOperationDenialKind::ClockWakeMismatch =>
            {
                WorthQueryOutputReadinessContractDenial::from_detail("clock-wake-mismatch").into()
            }
            other => WorthQueryOutputReadinessContractDenial::from_detail(other.to_string()).into(),
        })?;
        Ok(temporal)
    }
}

type ReminderBinding = domain::WorthQueryApplicationConditionalOperationBinding<
    DesktopReminderSchema,
    FireReminder,
    FireReminderInput,
    DesktopReminderDomain,
    DesktopReminderOperation,
    DesktopReminderFamily,
>;

fn reminder_binding(definition: &ReminderDefinition) -> ReminderBinding {
    domain::WorthQueryApplicationConditionalOperationBinding::declare(
        FireReminder::reference(),
        definition.reference(),
    )
}

impl<Schedule: ReminderSchedule> WorthQueryApplicationContribution<DesktopReminderSchema>
    for DesktopReminderContribution<Schedule>
{
    type Configuration = DesktopReminderConfig<Schedule::Clock>;

    fn contracts(
        contracts: &mut WorthQueryApplicationContributionContracts<DesktopReminderSchema>,
    ) -> Result<(), primary_graph::WorthQueryPrimaryGraphInstallationDenial> {
        contracts.conditional::<DesktopReminderConditional<Schedule>>()?;
        Ok(())
    }

    fn configure(
        configuration: Self::Configuration,
        setup: &mut WorthQueryApplicationContributionSetup<'_, DesktopReminderSchema>,
    ) -> Result<(), primary_graph::WorthQueryPrimaryGraphInstallationDenial> {
        setup.handler::<MutateReminderBinding, _>(MutateReminderHandler {
            controls: configuration.controls.clone(),
        })?;
        setup.conditional::<DesktopReminderConditional<Schedule>>(configuration)
    }
}

pub fn installed<Schedule: ReminderSchedule>(
    home: &ReminderHome<Schedule>,
) -> Arc<InstalledDesktopReminder<Schedule::Clock>> {
    home.runtime()
        .conditional::<DesktopReminderConditional<Schedule>>()
        .expect("desktop reminder conditional installed")
}
