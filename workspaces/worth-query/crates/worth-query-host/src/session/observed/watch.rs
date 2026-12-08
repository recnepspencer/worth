//! A key-scoped wake handle whose reads re-admit disclosure.
use worth_query_execution::facade::observed::WorthQueryObservedSignalWatch;

use super::{
    ApplicationSchema, Call, ObservedDenial, ObservedReader, ObservedValue, Outcome,
    SessionObserved, WorthObservedChannel,
};

pub struct ObservedWatch<
    'session,
    'home,
    Schema: ApplicationSchema,
    Program,
    Channel: WorthObservedChannel<Schema>,
> {
    reader: ObservedReader<'session, 'home, Schema, Program>,
    key: Channel::Key,
    signal: WorthQueryObservedSignalWatch,
}

impl<'session, 'home, Schema: ApplicationSchema, Program>
    SessionObserved<'session, 'home, Schema, Program>
{
    pub fn watch<C: WorthObservedChannel<Schema>>(
        &self,
        key: C::Key,
    ) -> Result<ObservedWatch<'session, 'home, Schema, Program, C>, ObservedDenial> {
        let outcome = self.session.observed_call::<C>(key.clone(), Call::Watch)?;
        let Outcome::Watch(signal) = outcome else {
            unreachable!("watch returns its wake handle")
        };
        Ok(ObservedWatch {
            reader: self.reader(),
            key,
            signal,
        })
    }
}

impl<Schema: ApplicationSchema, Program, C: WorthObservedChannel<Schema>>
    ObservedWatch<'_, '_, Schema, Program, C>
{
    pub fn generation(&self) -> u64 {
        self.signal.generation()
    }

    /// Checkpoint the generation before reading to avoid missing a publication.
    pub fn read(&self) -> Result<ObservedValue<C::Value>, ObservedDenial> {
        self.reader.read::<C>(self.key.clone())
    }

    /// Wait for publication or the key's scheduled freshness deadline.
    pub async fn changed_since(
        &self,
        generation: u64,
    ) -> Result<ObservedValue<C::Value>, ObservedDenial> {
        let deadline = self.reader.next_wake::<C>(self.key.clone())?;
        self.signal
            .changed_since(generation, deadline)
            .await
            .map_err(|cause| ObservedDenial::Signal(Box::new(cause)))?;
        self.read()
    }
}
