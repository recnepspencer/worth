//! Derived actions for the Daymark court.
use super::schema::*;
use worth_foundational::facade::WorthValue;
use worth_query_decl::facade::application_identity::ApplicationIdentityNamespace;
use worth_query_decl::facade::application_schema::*;
use worth_query_decl::facade::{worth_query_identity_namespace, WorthQueryAction};

pub const SET_STATE_NS: ApplicationIdentityNamespace =
    worth_query_identity_namespace!("daymark.unified.set-state.v1");
pub const RESCHEDULE_NS: ApplicationIdentityNamespace =
    worth_query_identity_namespace!("daymark.unified.reschedule.v1");
pub const RENAME_PROJECT_NS: ApplicationIdentityNamespace =
    worth_query_identity_namespace!("daymark.unified.rename-project.v1");
pub const PROBE_KEY_NS: ApplicationIdentityNamespace =
    worth_query_identity_namespace!("daymark.unified.probe-occupied-key.v1");
pub const EXHAUST_KEY_NS: ApplicationIdentityNamespace =
    worth_query_identity_namespace!("daymark.unified.exhaust-auto-key.v1");

thread_local! {
    static THREAD_CAPTURED_SEED: std::cell::Cell<Option<[u8; 32]>> =
        const { std::cell::Cell::new(None) };
}

/// Takes the probe-0 seed captured on the current test thread only, keeping
/// seed observation isolated from parallel test threads.
pub fn take_captured_auto_key_seed() -> Option<[u8; 32]> {
    THREAD_CAPTURED_SEED.with(|slot| slot.take())
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
pub struct SequencedAutoKey(pub u64);

impl worth_query_host::facade::WorthQueryAutoIdempotencyKey for SequencedAutoKey {
    fn derive_auto_key(seed: [u8; 32], probe: u64) -> Self {
        if probe == 0 {
            THREAD_CAPTURED_SEED.with(|slot| slot.set(Some(seed)));
        }
        Self(probe + 1)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
pub struct ConstantAutoKey(pub u64);

impl worth_query_host::facade::WorthQueryAutoIdempotencyKey for ConstantAutoKey {
    fn derive_auto_key(_seed: [u8; 32], _probe: u64) -> Self {
        Self(1)
    }
}

pub struct ConstantKeyContext;
impl ApplicationBindingContext<DaymarkSchema> for ConstantKeyContext {
    type PrincipalBinding = DaymarkPrincipal;
    type Mapping = ExternalMapping;
    type Principal = Principal;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    type IdempotencyKey = ConstantAutoKey;
    type DenialBinding = BodyDenialBinding;
    const IDEMPOTENCY_IDENTITY: &'static str =
        worth_query_decl::facade::worth_query_identity!(EXHAUST_KEY_NS, idempotency);
    fn principal_binding() -> ApplicationPrincipalBindingRef<
        DaymarkSchema,
        DaymarkPrincipal,
        ExternalMapping,
        Principal,
        u64,
        U64ApplicationValueBinding,
    > {
        DaymarkPrincipal::reference()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, WorthValue, WorthQueryAction)]
#[worth_query(
    schema = DaymarkSchema,
    context = ConstantKeyContext,
    namespace = EXHAUST_KEY_NS,
    input = ExhaustedKeyTaskStateInput,
    operation = ExhaustedKeyTaskStateOperation,
    binding = ExhaustedKeyTaskStateBinding,
    delivery = ExhaustedKeyTaskStateDelivery,
    body,
    program,
    reads(Task),
)]
pub struct ExhaustedKeyTaskState {
    #[worth_query(scope = TaskFactsValue::COL.task_key)]
    pub task: u64,
    pub state: String,
}

pub fn exhausted_key_task_state_definition() -> ApplicationOperationDefinition<
    DaymarkSchema,
    ExhaustedKeyTaskStateOperation,
    ExhaustedKeyTaskState,
> {
    ExhaustedKeyTaskStateOperation::reference()
        .typed_body()
        .assign_input(
            TaskFactsValue::COL.state,
            ExhaustedKeyTaskState::state_input(),
        )
        .finish_pure_definition()
        .expect("exhausted_key_task_state body admits")
}

pub struct SequencedKeyContext;
impl ApplicationBindingContext<DaymarkSchema> for SequencedKeyContext {
    type PrincipalBinding = DaymarkPrincipal;
    type Mapping = ExternalMapping;
    type Principal = Principal;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    type IdempotencyKey = SequencedAutoKey;
    type DenialBinding = BodyDenialBinding;
    const IDEMPOTENCY_IDENTITY: &'static str =
        worth_query_decl::facade::worth_query_identity!(PROBE_KEY_NS, idempotency);
    fn principal_binding() -> ApplicationPrincipalBindingRef<
        DaymarkSchema,
        DaymarkPrincipal,
        ExternalMapping,
        Principal,
        u64,
        U64ApplicationValueBinding,
    > {
        DaymarkPrincipal::reference()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, WorthValue, WorthQueryAction)]
#[worth_query(
    schema = DaymarkSchema,
    context = SequencedKeyContext,
    namespace = PROBE_KEY_NS,
    input = ProbeOccupiedTaskStateInput,
    operation = ProbeOccupiedTaskStateOperation,
    binding = ProbeOccupiedTaskStateBinding,
    delivery = ProbeOccupiedTaskStateDelivery,
    body,
    program,
    reads(Task),
)]
pub struct ProbeOccupiedTaskState {
    #[worth_query(scope = TaskFactsValue::COL.task_key)]
    pub task: u64,
    pub state: String,
}

pub fn probe_occupied_task_state_definition() -> ApplicationOperationDefinition<
    DaymarkSchema,
    ProbeOccupiedTaskStateOperation,
    ProbeOccupiedTaskState,
> {
    ProbeOccupiedTaskStateOperation::reference()
        .typed_body()
        .assign_input(
            TaskFactsValue::COL.state,
            ProbeOccupiedTaskState::state_input(),
        )
        .finish_pure_definition()
        .expect("probe_occupied_task_state body admits")
}

#[derive(Clone, Debug, PartialEq, Eq, WorthValue, serde::Deserialize, WorthQueryAction)]
#[worth_query(
    schema = DaymarkSchema,
    context = DaymarkContext,
    namespace = SET_STATE_NS,
    input = SetTaskStateInput,
    operation = SetTaskStateOperation,
    binding = SetTaskStateBinding,
    delivery = SetTaskStateDelivery,
    body,
    program,
    reads(Task),
)]
pub struct SetTaskState {
    #[worth_query(scope = TaskFactsValue::COL.task_key)]
    pub task: u64,
    pub state: String,
}

pub fn set_task_state_definition(
) -> ApplicationOperationDefinition<DaymarkSchema, SetTaskStateOperation, SetTaskState> {
    SetTaskStateOperation::reference()
        .typed_body()
        .assign_input(TaskFactsValue::COL.state, SetTaskState::state_input())
        .finish_pure_definition()
        .expect("set_task_state body admits")
}

#[derive(Clone, Debug, serde::Serialize, WorthQueryAction)]
#[worth_query(
    schema = DaymarkSchema,
    context = DaymarkContext,
    namespace = RESCHEDULE_NS,
    input = RescheduleTaskInput,
    operation = RescheduleTaskOperation,
    binding = RescheduleTaskBinding,
    delivery = RescheduleTaskDelivery,
    body,
    program,
    reads(Task),
)]
pub struct RescheduleTask {
    #[worth_query(scope = TaskFactsValue::COL.task_key)]
    pub task: u64,
    pub due_date: Option<CanonicalDate>,
}

pub fn reschedule_task_definition(
) -> ApplicationOperationDefinition<DaymarkSchema, RescheduleTaskOperation, RescheduleTask> {
    RescheduleTaskOperation::reference()
        .typed_body()
        .assign_optional_input(
            TaskFactsValue::COL.due_date,
            RescheduleTask::due_date_input(),
        )
        .finish_pure_definition()
        .expect("reschedule_task body admits")
}

#[derive(Clone, Debug, WorthValue, WorthQueryAction)]
#[worth_query(
    schema = DaymarkSchema,
    context = DaymarkContext,
    namespace = RENAME_PROJECT_NS,
    input = RenameProjectInput,
    operation = RenameProjectOperation,
    binding = RenameProjectBinding,
    delivery = RenameProjectDelivery,
    body,
    program,
    reads(Project),
    validate = label_on_one_line,
)]
pub struct RenameProject {
    #[worth_query(scope = ProjectFactsValue::COL.project_key)]
    pub project: u64,
    pub label: String,
}

/// The action's own end-user validation reason.
pub const LABEL_REASON: &str = "Enter a project label on one line.";

fn label_on_one_line(input: &RenameProject) -> Result<(), &'static str> {
    let label = input.label.trim();
    (!label.is_empty() && !label.chars().any(char::is_control))
        .then_some(())
        .ok_or(LABEL_REASON)
}

pub fn rename_project_definition(
) -> ApplicationOperationDefinition<DaymarkSchema, RenameProjectOperation, RenameProject> {
    RenameProjectOperation::reference()
        .typed_body()
        .assign_input(ProjectFactsValue::COL.label, RenameProject::label_input())
        .finish_pure_definition()
        .expect("rename_project body admits")
}

const DISABLE_MAPPING_NS: ApplicationIdentityNamespace =
    worth_query_identity_namespace!("daymark.unified.disable-mapping.v1");

pub(super) fn watcher_identity(
) -> worth_query_decl::facade::authentication::WorthQueryExternalPrincipalIdentity {
    worth_query_decl::facade::authentication::WorthQueryExternalPrincipalIdentity::new(
        super::program::DaymarkIssuer,
        "watcher",
    )
    .unwrap()
}

#[derive(Clone, Debug, PartialEq, Eq, WorthValue, serde::Deserialize, WorthQueryAction)]
#[worth_query(
    schema = DaymarkSchema,
    context = DaymarkContext,
    namespace = DISABLE_MAPPING_NS,
    scope = ExternalIdentityValue::COL.identity,
    scope_const = watcher_identity(),
    input = DisableMappingInput,
    operation = DisableMappingOperation,
    binding = DisableMappingBinding,
    delivery = DisableMappingDelivery,
    body,
    program,
    reads(ExternalMapping),
)]
pub struct DisableMapping {}

pub fn disable_mapping_definition(
) -> ApplicationOperationDefinition<DaymarkSchema, DisableMappingOperation, DisableMapping> {
    DisableMappingOperation::reference()
        .typed_body()
        .assign(
            ExternalIdentityValue::COL.status,
            worth_query_decl::facade::authentication::WorthQueryPrincipalMappingStatus::Disabled,
        )
        .finish_pure_definition()
        .expect("mapping disable body admits")
}
