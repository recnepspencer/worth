//! Process-local observations selected and authorized through a live session.
use std::time::Duration;

use worth_execution::MonotonicDeadline;
use worth_query_declaration::facade::application_schema::{
    observed::{ObservedPublication, ObservedValue, WorthObservedChannel},
    ApplicationSchema,
};
use worth_query_execution::facade::observed::{
    WorthQueryObservedCall as Call, WorthQueryObservedOutcome as Outcome,
};

pub use worth_query_execution::facade::observed::{ObservedDenial, ObservedIngestReceipt};

use super::WorthQueryHostSession;

mod watch;
pub use watch::ObservedWatch;

/// Authorized delivery and inspection of the Home's installed channels.
pub struct SessionObserved<'session, 'home, Schema: ApplicationSchema, Program> {
    session: &'session WorthQueryHostSession<'home, Schema, Program>,
}

/// A loan that can inspect observations but cannot publish samples.
pub struct ObservedReader<'session, 'home, Schema: ApplicationSchema, Program> {
    session: &'session WorthQueryHostSession<'home, Schema, Program>,
}

impl<'home, Schema: ApplicationSchema, Program> WorthQueryHostSession<'home, Schema, Program> {
    pub fn observed(&self) -> SessionObserved<'_, 'home, Schema, Program> {
        SessionObserved { session: self }
    }
}

impl<'session, 'home, Schema: ApplicationSchema, Program>
    SessionObserved<'session, 'home, Schema, Program>
{
    pub fn publish<C: WorthObservedChannel<Schema>>(
        &self,
        observation: ObservedPublication<C::Key, C::Value>,
    ) -> Result<ObservedIngestReceipt, ObservedDenial> {
        let outcome = self
            .session
            .observed_call::<C>(observation.key, Call::Publish(observation.value))?;
        let Outcome::Published(receipt) = outcome else {
            unreachable!("publish returns its receipt")
        };
        Ok(receipt)
    }

    pub fn reader(&self) -> ObservedReader<'session, 'home, Schema, Program> {
        ObservedReader {
            session: self.session,
        }
    }

    pub fn read<C: WorthObservedChannel<Schema>>(
        &self,
        key: C::Key,
    ) -> Result<ObservedValue<C::Value>, ObservedDenial> {
        self.reader().read::<C>(key)
    }

    pub fn next_wake<C: WorthObservedChannel<Schema>>(
        &self,
        key: C::Key,
    ) -> Result<Option<Duration>, ObservedDenial> {
        self.reader().next_wake::<C>(key)
    }

    /// Read the authorized key's pending expiry on the Home's admission
    /// clock. Use its remaining duration to arm an external timer.
    /// A successful read leaves the sample and its wake untouched.
    pub fn next_deadline<C: WorthObservedChannel<Schema>>(
        &self,
        key: C::Key,
    ) -> Result<Option<MonotonicDeadline>, ObservedDenial> {
        self.reader().next_deadline::<C>(key)
    }
}

impl<Schema: ApplicationSchema, Program> ObservedReader<'_, '_, Schema, Program> {
    pub fn read<C: WorthObservedChannel<Schema>>(
        &self,
        key: C::Key,
    ) -> Result<ObservedValue<C::Value>, ObservedDenial> {
        let outcome = self.session.observed_call::<C>(key, Call::Read)?;
        let Outcome::Read(observation) = outcome else {
            unreachable!("read returns its observation")
        };
        Ok(observation)
    }

    pub fn next_wake<C: WorthObservedChannel<Schema>>(
        &self,
        key: C::Key,
    ) -> Result<Option<Duration>, ObservedDenial> {
        let outcome = self.session.observed_call::<C>(key, Call::NextWake)?;
        let Outcome::NextWake(deadline) = outcome else {
            unreachable!("next wake returns its deadline")
        };
        Ok(deadline)
    }

    /// Read the authorized key's pending expiry on the Home's admission
    /// clock. Returns `None` when no expiry is pending. Reading this deadline
    /// leaves the sample and its wake untouched.
    pub fn next_deadline<C: WorthObservedChannel<Schema>>(
        &self,
        key: C::Key,
    ) -> Result<Option<MonotonicDeadline>, ObservedDenial> {
        let outcome = self.session.observed_call::<C>(key, Call::NextDeadline)?;
        let Outcome::NextDeadline(deadline) = outcome else {
            unreachable!("deadline inspection returns its deadline")
        };
        Ok(deadline)
    }
}

impl<Schema: ApplicationSchema, Program> WorthQueryHostSession<'_, Schema, Program> {
    fn observed_call<C: WorthObservedChannel<Schema>>(
        &self,
        key: C::Key,
        call: Call<C::Value>,
    ) -> Result<Outcome<C::Value>, ObservedDenial> {
        let scope = self.fresh_scope();
        let principal = self.call_principal();
        let request = self.request_as(&principal, &scope);
        self.with_funded_advancement(&scope, |phase| {
            request.observed_call::<C>(&phase, key, call)
        })
        .map_err(|cause| ObservedDenial::Execution(Box::new(cause)))?
    }
}
