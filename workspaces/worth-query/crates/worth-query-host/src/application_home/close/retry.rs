//! Retry retained close custody without replaying preflight or Query service.
use super::*;

impl<Schema: ApplicationSchema, Program: 'static>
    WorthQueryApplicationHomeCloseRefused<Schema, Program>
{
    pub fn try_close(
        mut self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<WorthQueryApplicationHomeClosed, Self> {
        let funding = self.funding.take();
        worth_execution::run_with_execution_stack(move || {
            self.try_close_on_execution_stack(request)
        })
        .map_err(|mut refusal| {
            refusal.funding = funding.or(refusal.funding);
            refusal
        })
    }

    #[inline(never)]
    fn try_close_on_execution_stack(
        self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<WorthQueryApplicationHomeClosed, Self> {
        match self.custody.into_custody() {
            CloseCustody::WorldAdmission { home, .. }
            | CloseCustody::QueryAdmission { home, .. } => home.close(request),
            CloseCustody::World { query, home } => match home.try_seal_world(request) {
                Ok(home) => retirement::finish_after_world(query, home, request),
                Err(home) => Err(Self::from_custody(CloseCustody::World { query, home })),
            },
            CloseCustody::MemoryWorld { query, .. } => memory::finish(query, request),
            CloseCustody::QueryRetirement {
                query,
                home,
                cause: _,
            }
            | CloseCustody::MaintenanceRetirement {
                query,
                home,
                cause: _,
            } => retirement::advance(query, home, request),
            CloseCustody::QueryReleased {
                cause: _,
                posture,
                retired_query,
            } => Self::retry_released_query_close(posture, retired_query, request),
        }
    }

    #[inline(never)]
    fn retry_released_query_close(
        posture: ApplicationHomeClosePosture,
        retired_query: Option<WorthQueryRetiredHomeQuery>,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<WorthQueryApplicationHomeClosed, Self> {
        let outcome = match posture {
            ApplicationHomeClosePosture::RecoveryRequired(home) => home.try_release(request),
            ApplicationHomeClosePosture::Serving(home) => home.close(request),
        };
        classify_released_query(outcome, retired_query)
    }
}
