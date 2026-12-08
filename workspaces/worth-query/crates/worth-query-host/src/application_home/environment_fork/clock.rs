//! A sandbox's own durable clock.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::application_home::HomeForkDenial;
use worth_execution::ExecutionAllocationPolicy;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution::facade::primary_graph::WorthQueryPrimaryGraphApplicationRuntime;

use super::fork::ForkCustody;
use super::typestate::Sandboxed;
use super::{AuthContext, Fork, ForkDenial};
use crate::program::InstallableProgram;

/// The time read by application code in the fork. The forker moves it
/// forward, and its reading survives reopening.
pub struct ForkClock<'fork, Schema> {
    graph: &'fork WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    custody: &'fork ForkCustody,
}

impl<P: InstallableProgram, Promotion> Fork<P, Sandboxed, Promotion> {
    /// The fork's clock. A fork created without one has no reading.
    pub fn clock(&self) -> ForkClock<'_, P::Schema> {
        ForkClock {
            graph: self.graph(),
            custody: &self.custody,
        }
    }
}

impl<Schema: ApplicationSchema> ForkClock<'_, Schema> {
    pub fn now(&self) -> Result<SystemTime, ForkDenial> {
        let reading = self
            .custody
            .current()?
            .clock_unix_nanos
            .ok_or(HomeForkDenial::NoControlledClock)?;
        Ok(UNIX_EPOCH + Duration::from_nanos(reading))
    }

    /// Move the clock forward to `time`, durably.
    pub fn advance_to(
        &self,
        time: SystemTime,
        auth: &AuthContext<Schema>,
    ) -> Result<(), ForkDenial> {
        self.custody.require_forker(auth.principal())?;
        let unix_nanos = time
            .duration_since(UNIX_EPOCH)
            .ok()
            .and_then(|elapsed| u64::try_from(elapsed.as_nanos()).ok())
            .ok_or(HomeForkDenial::ClockMovedBackward)?;
        self.graph.with_funded_application_completion(
            auth.scope(),
            ExecutionAllocationPolicy::SystemAllocation,
            |phase| {
                let execution =
                    phase.checked_execution_request_for(self.graph.product_runtime())?;
                let _turn = self.custody.environments.lifecycle();
                self.custody.active_pin(self.graph)?;
                let catalog = self.custody.environments.catalog();
                Ok(catalog.set_clock(&execution, self.custody.id(), unix_nanos)?)
            },
        )?
    }
}
