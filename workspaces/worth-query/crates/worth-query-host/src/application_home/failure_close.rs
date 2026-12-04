//! Explicit disposal keeps each actual Home close phase on refusal.
use super::{close::*, refusal::*, runtime::DirectoryHome};
use worth_execution::ExecutionRequest;
use worth_query_declaration::facade::application_schema::ApplicationSchemaComposition;
use worth_query_execution::facade::{
    application_home_integration::*, primary_graph::WorthQueryPrimaryGraphInstallationDenial,
};
use worth_store_application::*;

pub struct WorthQueryApplicationHomeOpeningClosed {
    outcome: Option<ApplicationHomeCloseOutcome>,
    retired_query:
        Option<worth_query_execution::facade::application_installation::WorthQueryRetiredHomeQuery>,
}
impl WorthQueryApplicationHomeOpeningClosed {
    pub fn directory_outcome(&self) -> Option<&ApplicationHomeCloseOutcome> {
        self.outcome.as_ref()
    }
    fn from_query_closed(closed: WorthQueryApplicationHomeClosed) -> Self {
        let (outcome, retired_query) = closed.into_parts();
        Self {
            outcome: match outcome {
                WorthQueryApplicationHomeCloseReport::Directory(outcome) => Some(outcome),
                WorthQueryApplicationHomeCloseReport::Memory(_) => None,
            },
            retired_query,
        }
    }
    pub fn reclaim(self) {
        let Self {
            outcome,
            retired_query,
        } = self;
        drop(outcome);
        if let Some(retired_query) = retired_query {
            retired_query.reclaim();
        }
    }
}
pub struct WorthQueryApplicationHomeOpeningCloseRefused<
    Schema: ApplicationSchemaComposition,
    Program,
> {
    custody: Box<OpeningCloseCustody<Schema, Program>>,
    pub(super) funding: Option<Box<super::close_policy::HomeCloseFunding>>,
}
impl<Schema: ApplicationSchemaComposition, Program>
    WorthQueryApplicationHomeOpeningCloseRefused<Schema, Program>
{
    #[inline(never)]
    fn from_custody(custody: OpeningCloseCustody<Schema, Program>) -> Self {
        Self {
            custody: Box::new(custody),
            funding: None,
        }
    }
}
enum OpeningCloseCustody<Schema: ApplicationSchemaComposition, Program> {
    Unrecovered(UnrecoveredApplicationHomeCloseRefused),
    Unshared(UnsharedApplicationHomeCloseRefused),
    World {
        query: Box<WorldQueryPreparation<Schema, Program>>,
        home: WorldHomeCloseRefused<(), (), (), (), ()>,
    },
    ReleasedQuery(WorthQueryApplicationHomeCloseRefused<Schema, Program>),
}
mod preparation;
mod retirement_plan;
use preparation::*;
impl<Schema: ApplicationSchemaComposition, Program: 'static>
    WorthQueryApplicationHomeOpenRefused<Schema, Program>
{
    pub(super) fn close_request(
        mut self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<
        WorthQueryApplicationHomeOpeningClosed,
        WorthQueryApplicationHomeOpeningCloseRefused<Schema, Program>,
    > {
        let funding = self.funding.take();
        worth_execution::run_with_execution_stack(move || self.close_on_execution_stack(request))
            .map_err(|mut refusal| {
                refusal.funding = funding;
                refusal
            })
    }

    #[inline(never)]
    fn close_on_execution_stack(
        self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<
        WorthQueryApplicationHomeOpeningClosed,
        WorthQueryApplicationHomeOpeningCloseRefused<Schema, Program>,
    > {
        retirement_plan::prepare(self.into_opening_failure()).execute(request)
    }
}

#[inline(never)]
fn close_unrecovered<Schema: ApplicationSchemaComposition, Program: 'static>(
    home: UnrecoveredApplicationHome,
    request: &ExecutionRequest<'_, '_>,
) -> Result<
    WorthQueryApplicationHomeOpeningClosed,
    WorthQueryApplicationHomeOpeningCloseRefused<Schema, Program>,
> {
    match home.close(request) {
        Ok(outcome) => classify_released(outcome),
        Err(home) => Err(WorthQueryApplicationHomeOpeningCloseRefused::from_custody(
            OpeningCloseCustody::Unrecovered(home),
        )),
    }
}
#[inline(never)]
fn close_unshared<Schema: ApplicationSchemaComposition, Program: 'static>(
    home: UnsharedReadmittedApplicationHome,
    request: &ExecutionRequest<'_, '_>,
) -> Result<
    WorthQueryApplicationHomeOpeningClosed,
    WorthQueryApplicationHomeOpeningCloseRefused<Schema, Program>,
> {
    match home.close(request) {
        Ok(outcome) => classify_released(outcome),
        Err(home) => Err(WorthQueryApplicationHomeOpeningCloseRefused::from_custody(
            OpeningCloseCustody::Unshared(home),
        )),
    }
}
#[inline(never)]
fn close_world_preparation<Schema: ApplicationSchemaComposition, Program: 'static>(
    query: Box<WorldQueryPreparation<Schema, Program>>,
    home: DirectoryHome,
    request: &ExecutionRequest<'_, '_>,
) -> Result<
    WorthQueryApplicationHomeOpeningClosed,
    WorthQueryApplicationHomeOpeningCloseRefused<Schema, Program>,
> {
    match home.seal_world(request) {
        Ok(home) => {
            drop(query);
            classify_released(home.finish_close(request))
        }
        Err(home) => Err(WorthQueryApplicationHomeOpeningCloseRefused::from_custody(
            OpeningCloseCustody::World { query, home },
        )),
    }
}
#[inline(never)]
fn classify_released<Schema: ApplicationSchemaComposition, Program: 'static>(
    outcome: ApplicationHomeCloseOutcome,
) -> Result<
    WorthQueryApplicationHomeOpeningClosed,
    WorthQueryApplicationHomeOpeningCloseRefused<Schema, Program>,
> {
    super::close::classify_released_query(outcome, None)
        .map(WorthQueryApplicationHomeOpeningClosed::from_query_closed)
        .map_err(|home| {
            WorthQueryApplicationHomeOpeningCloseRefused::from_custody(
                OpeningCloseCustody::ReleasedQuery(home),
            )
        })
}
impl<Schema: ApplicationSchemaComposition, Program> std::fmt::Debug
    for WorthQueryApplicationHomeOpeningCloseRefused<Schema, Program>
{
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.custody.as_ref() {
            OpeningCloseCustody::Unrecovered(home) => {
                f.debug_tuple("Unrecovered").field(home.reason()).finish()
            }
            OpeningCloseCustody::Unshared(home) => {
                f.debug_tuple("Unshared").field(home.reason()).finish()
            }
            OpeningCloseCustody::World { query, home } => f
                .debug_struct("World")
                .field("opening", &query.detail())
                .field("close", home.reason())
                .finish(),
            OpeningCloseCustody::ReleasedQuery(home) => home.fmt(f),
        }
    }
}
impl<Schema: ApplicationSchemaComposition, Program: 'static>
    WorthQueryApplicationHomeOpeningCloseRefused<Schema, Program>
{
    pub fn try_close(
        mut self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<WorthQueryApplicationHomeOpeningClosed, Self> {
        let funding = self.funding.take();
        worth_execution::run_with_execution_stack(move || {
            self.try_close_on_execution_stack(request)
        })
        .map_err(|mut refusal| {
            refusal.funding = funding;
            refusal
        })
    }

    #[inline(never)]
    fn try_close_on_execution_stack(
        self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<WorthQueryApplicationHomeOpeningClosed, Self> {
        match *self.custody {
            OpeningCloseCustody::Unrecovered(home) => match home.try_close(request) {
                Ok(outcome) => classify_released(outcome),
                Err(home) => Err(Self::from_custody(OpeningCloseCustody::Unrecovered(home))),
            },
            OpeningCloseCustody::Unshared(home) => match home.try_close(request) {
                Ok(outcome) => classify_released(outcome),
                Err(home) => Err(Self::from_custody(OpeningCloseCustody::Unshared(home))),
            },
            OpeningCloseCustody::World { query, home } => match home.try_seal_world(request) {
                Ok(home) => {
                    drop(query);
                    classify_released(home.finish_close(request))
                }
                Err(home) => Err(Self::from_custody(OpeningCloseCustody::World {
                    query,
                    home,
                })),
            },
            OpeningCloseCustody::ReleasedQuery(home) => home
                .try_close(request)
                .map(WorthQueryApplicationHomeOpeningClosed::from_query_closed)
                .map_err(|home| Self::from_custody(OpeningCloseCustody::ReleasedQuery(home))),
        }
    }
}

impl<Schema: ApplicationSchemaComposition, Program> OpeningCloseCustody<Schema, Program>
where
    Schema: 'static,
    Program: 'static,
{
    fn report_cause(&self) -> &dyn worth_execution::report::Reportable {
        match self {
            Self::Unrecovered(home) => home.reason(),
            Self::Unshared(home) => home.reason(),
            Self::World { home, .. } => home.reason(),
            Self::ReleasedQuery(cause) => cause,
        }
    }
}

worth_query_admission::query_denial_report!(
    impl [Schema: ApplicationSchemaComposition + 'static, Program: 'static]
    WorthQueryApplicationHomeOpeningCloseRefused<Schema, Program>, denial => {
        worth_query_admission::query_denial_description!(
            "query.host.opening.close",
            from denial.custody.report_cause(),
            "The refused Home opening could not close."
        )
    }
);

impl<Schema: ApplicationSchemaComposition + 'static, Program: 'static> std::error::Error
    for WorthQueryApplicationHomeOpeningCloseRefused<Schema, Program>
{
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(self.custody.report_cause())
    }
}
