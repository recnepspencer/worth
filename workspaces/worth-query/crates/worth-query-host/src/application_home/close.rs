//! Original Query custody is admitted before World seal and retained afterward.
use super::runtime::*;
use std::sync::Arc;
use worth_execution::ExecutionRequest;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution::facade::{
    application_installation::{
        WorthQueryPreparedHomeQuery, WorthQueryRetiredHomeQuery, WorthQueryRetiringHomeQuery,
    },
    primary_graph::{WorthQueryHomeRetirementDenial, WorthQueryHomeRetirementOwner},
};
use worth_store_application::*;
mod maintenance;
mod memory;
mod serving;
use serving::ServingHomeState;
mod retirement;
mod retry;

mod outcome;
pub use outcome::{WorthQueryApplicationHomeCloseReport, WorthQueryApplicationHomeClosed};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryApplicationHomeClosePhase {
    WorldAdmission,
    QueryAdmission,
    WorldClose,
    QueryRetirement,
    MaintenanceRetirement,
    PhysicalClose,
}

impl WorthQueryApplicationHomeClosePhase {
    const fn label(self) -> &'static str {
        match self {
            Self::WorldAdmission => "world-admission",
            Self::QueryAdmission => "query-admission",
            Self::WorldClose => "world-close",
            Self::QueryRetirement => "query-retirement",
            Self::MaintenanceRetirement => "maintenance-retirement",
            Self::PhysicalClose => "physical-close",
        }
    }
}

pub struct WorthQueryApplicationHomeCloseRefused<Schema, Program> {
    custody: Box<CloseCustody<Schema, Program>>,
    branch_holder: Option<WorthQueryHomeRetirementOwner>,
    pub(super) funding: Option<Box<super::close_policy::HomeCloseFunding>>,
}
impl<Schema, Program> WorthQueryApplicationHomeCloseRefused<Schema, Program> {
    #[inline(never)]
    fn from_custody(custody: CloseCustody<Schema, Program>) -> Self {
        let branch_holder = match &custody {
            CloseCustody::WorldAdmission { home, .. }
            | CloseCustody::QueryAdmission { home, .. }
                if home.owned.has_environment_fork() =>
            {
                Some(WorthQueryHomeRetirementOwner::EnvironmentFork)
            }
            _ => None,
        };
        Self {
            custody: Box::new(custody),
            branch_holder,
            funding: None,
        }
    }

    /// A live branch handle observed by the close attempt. The refusal keeps
    /// its original World or Query cause as well.
    pub const fn retained_branch_holder(&self) -> Option<WorthQueryHomeRetirementOwner> {
        self.branch_holder
    }

    pub fn phase(&self) -> WorthQueryApplicationHomeClosePhase {
        match self.custody.as_ref() {
            CloseCustody::WorldAdmission { .. } => {
                WorthQueryApplicationHomeClosePhase::WorldAdmission
            }
            CloseCustody::QueryAdmission { .. } => {
                WorthQueryApplicationHomeClosePhase::QueryAdmission
            }
            CloseCustody::World { .. } | CloseCustody::MemoryWorld { .. } => {
                WorthQueryApplicationHomeClosePhase::WorldClose
            }
            CloseCustody::QueryRetirement { .. } => {
                WorthQueryApplicationHomeClosePhase::QueryRetirement
            }
            CloseCustody::MaintenanceRetirement { .. } => {
                WorthQueryApplicationHomeClosePhase::MaintenanceRetirement
            }
            CloseCustody::QueryReleased { .. } => {
                WorthQueryApplicationHomeClosePhase::PhysicalClose
            }
        }
    }
}
enum CloseCustody<Schema, Program> {
    WorldAdmission {
        home: WorthQueryApplicationHome<Schema, Program>,
        cause: Arc<ApplicationHomeCloseDenial>,
    },
    QueryAdmission {
        home: WorthQueryApplicationHome<Schema, Program>,
        cause: Arc<WorthQueryHomeRetirementDenial>,
    },
    World {
        query: WorthQueryPreparedHomeQuery<Schema, Program>,
        home: WorldHomeCloseRefused<(), (), (), (), ()>,
    },
    MemoryWorld {
        query: WorthQueryPreparedHomeQuery<Schema, Program>,
        cause: Arc<ApplicationHomeCloseDenial>,
    },
    QueryRetirement {
        query: WorthQueryRetiringHomeQuery<Schema, Program>,
        home: WorldSealedApplicationHome,
        cause: Arc<WorthQueryHomeRetirementDenial>,
    },
    MaintenanceRetirement {
        query: WorthQueryRetiringHomeQuery<Schema, Program>,
        home: WorldSealedApplicationHome,
        cause: Arc<ApplicationHomeCloseDenial>,
    },
    QueryReleased {
        cause: Arc<ApplicationHomeCloseDenial>,
        posture: ApplicationHomeClosePosture,
        retired_query: Option<WorthQueryRetiredHomeQuery>,
    },
}
impl<Schema, Program> std::fmt::Debug for WorthQueryApplicationHomeCloseRefused<Schema, Program> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut output = f.debug_struct("WorthQueryApplicationHomeCloseRefused");
        output.field("reason", &self.detail());
        output.field("phase", &self.phase().label());
        if let Some(holder) = self.branch_holder {
            output.field("retained_branch_holder", &holder);
        }
        if let CloseCustody::QueryReleased {
            posture: ApplicationHomeClosePosture::RecoveryRequired(custody),
            ..
        } = self.custody.as_ref()
        {
            output.field("checkpoint", custody.checkpoint_result());
        }
        output.finish()
    }
}
impl<Schema: ApplicationSchema, Program: 'static> WorthQueryApplicationHome<Schema, Program> {
    /// Closes under a request whose execution funding is already admitted.
    pub fn close(
        self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<
        WorthQueryApplicationHomeClosed,
        WorthQueryApplicationHomeCloseRefused<Schema, Program>,
    > {
        let funding = super::close_policy::HomeCloseFunding::from_home(&self);
        worth_execution::run_with_execution_stack(move || self.close_on_execution_stack(request))
            .map_err(|mut refusal| {
                refusal.funding = funding.map(Box::new);
                refusal
            })
    }

    #[inline(never)]
    fn close_on_execution_stack(
        self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<
        WorthQueryApplicationHomeClosed,
        WorthQueryApplicationHomeCloseRefused<Schema, Program>,
    > {
        let world_admission = match &self.directory {
            Some(home) => home.preflight_world_close(request),
            None => self
                .query
                .preflight_memory_world_close(request)
                .map_err(ApplicationHomeCloseDenial::World),
        };
        if let Err(cause) = world_admission {
            return Err(WorthQueryApplicationHomeCloseRefused::from_custody(
                CloseCustody::WorldAdmission {
                    home: self,
                    cause: cause.into(),
                },
            ));
        }
        // Owned sessions and local subscriptions park only their aliases. On
        // refusal both resume with the original serving custody. A call still
        // lent by an owned session, or a live gesture, keeps the Home shared.
        let aliases = self.owned.park_query_aliases();
        let inner = match Arc::try_unwrap(self.inner) {
            Ok(inner) => inner,
            Err(inner) => {
                aliases.restore(&inner);
                return Err(WorthQueryApplicationHomeCloseRefused::from_custody(
                    CloseCustody::QueryAdmission {
                        home: Self::lend(inner),
                        cause: Arc::new(WorthQueryHomeRetirementDenial::Busy(
                            WorthQueryHomeRetirementOwner::ProgramRuntime,
                        )),
                    },
                ));
            }
        };
        let (query, directory, authorization, mut state) = ServingHomeState::take(inner);
        let admission = if directory.is_some() {
            query.prepare_home_retirement(request)
        } else {
            query.prepare_memory_home_retirement(request)
        };
        let query = match admission {
            Ok(query) => query,
            Err((query, cause)) => {
                let home = state.resume(query, directory, authorization);
                aliases.restore(&home.inner);
                return Err(WorthQueryApplicationHomeCloseRefused::from_custody(
                    CloseCustody::QueryAdmission {
                        home,
                        cause: cause.into(),
                    },
                ));
            }
        };
        let mut directory = directory.map(ErasedDirectoryHome::into_inner);
        let sealed = match &mut directory {
            Some(home) => home.begin_world_seal(request),
            None => query
                .begin_memory_world_close(request)
                .map_err(ApplicationHomeCloseDenial::World),
        };
        if let Err(cause) = sealed {
            let directory = directory.map(ErasedDirectoryHome::new);
            let home = state.resume(query.resume(), directory, authorization);
            aliases.restore(&home.inner);
            return Err(WorthQueryApplicationHomeCloseRefused::from_custody(
                CloseCustody::WorldAdmission {
                    home,
                    cause: cause.into(),
                },
            ));
        }
        state.release_holds();
        drop(state);
        let Some(home) = directory else {
            return memory::finish(query, request);
        };
        match home.seal_world(request) {
            Ok(home) => retirement::finish_after_world(query, home, request),
            Err(home) => Err(WorthQueryApplicationHomeCloseRefused::from_custody(
                CloseCustody::World { query, home },
            )),
        }
    }
}
impl<Schema, Program> WorthQueryApplicationHomeCloseRefused<Schema, Program> {
    pub fn directory_denial(&self) -> Option<&ApplicationHomeCloseDenial> {
        match self.custody.as_ref() {
            CloseCustody::World { home, .. } => Some(home.reason()),
            CloseCustody::WorldAdmission { cause, .. }
            | CloseCustody::MemoryWorld { cause, .. }
            | CloseCustody::QueryReleased { cause, .. }
            | CloseCustody::MaintenanceRetirement { cause, .. } => Some(cause),
            _ => None,
        }
    }

    pub fn query_denial(&self) -> Option<&WorthQueryHomeRetirementDenial> {
        match self.custody.as_ref() {
            CloseCustody::QueryAdmission { cause, .. }
            | CloseCustody::QueryRetirement { cause, .. } => Some(cause),
            _ => None,
        }
    }

    pub(super) fn retirement_stop(&self) -> super::WorthQueryHomeRetirementStop {
        use super::{WorthQueryHomeRetirementDenialCause as Cause, WorthQueryHomeRetirementStop};
        let cause = match self.custody.as_ref() {
            CloseCustody::World { home, .. } => Cause::World(home.shared_reason()),
            CloseCustody::WorldAdmission { cause, .. }
            | CloseCustody::MemoryWorld { cause, .. }
            | CloseCustody::QueryReleased { cause, .. }
            | CloseCustody::MaintenanceRetirement { cause, .. } => Cause::World(cause.clone()),
            CloseCustody::QueryAdmission { cause, .. }
            | CloseCustody::QueryRetirement { cause, .. } => Cause::Query(cause.clone()),
        };
        WorthQueryHomeRetirementStop::Close {
            phase: self.phase(),
            cause,
        }
    }

    pub fn detail(&self) -> String {
        match (self.directory_denial(), self.query_denial()) {
            (Some(cause), _) => cause.to_string(),
            (_, Some(cause)) => cause.to_string(),
            _ => "close refused".to_owned(),
        }
    }
}

impl<Schema: ApplicationSchema, Program> WorthQueryApplicationHomeCloseRefused<Schema, Program> {
    /// Pre-seal custody may restore the original Query service.
    pub fn resume(self) -> Result<WorthQueryApplicationHome<Schema, Program>, Self> {
        let funding = self.funding;
        let custody = match *self.custody {
            CloseCustody::WorldAdmission { home, .. }
            | CloseCustody::QueryAdmission { home, .. } => return Ok(home),
            custody => custody,
        };
        Err(Self {
            custody: Box::new(custody),
            branch_holder: self.branch_holder,
            funding,
        })
    }
}

pub(super) fn classify_released_query<Schema, Program>(
    outcome: ApplicationHomeCloseOutcome,
    retired_query: Option<WorthQueryRetiredHomeQuery>,
) -> Result<WorthQueryApplicationHomeClosed, WorthQueryApplicationHomeCloseRefused<Schema, Program>>
{
    match outcome {
        outcome @ ApplicationHomeCloseOutcome::Closed { .. } => {
            Ok(WorthQueryApplicationHomeClosed {
                outcome: WorthQueryApplicationHomeCloseReport::Directory(outcome),
                retired_query,
            })
        }
        ApplicationHomeCloseOutcome::CloseRefused { reason, posture } => Err(
            WorthQueryApplicationHomeCloseRefused::from_custody(CloseCustody::QueryReleased {
                cause: reason.into(),
                posture,
                retired_query,
            }),
        ),
    }
}

worth_query_admission::query_denial_report!(
    impl [Schema: 'static, Program: 'static]
    WorthQueryApplicationHomeCloseRefused<Schema, Program>, denial => {
        use worth_query_admission::query_denial_description as describe;
        match (denial.directory_denial(), denial.query_denial()) {
            (Some(cause), _) => describe!("query.host.close", from cause, "The Home could not close."),
            (_, Some(cause)) => describe!("query.host.close", from cause, "The Home could not close."),
            _ => describe!("query.host.close", Defect, "The Home close refusal lost its cause."),
        }
    }
);

impl<Schema, Program> std::error::Error for WorthQueryApplicationHomeCloseRefused<Schema, Program>
where
    Schema: 'static,
    Program: 'static,
{
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match (self.directory_denial(), self.query_denial()) {
            (Some(cause), _) => Some(cause),
            (_, Some(cause)) => Some(cause),
            _ => None,
        }
    }
}
