//! Exact closed calls. Flights live for one settlement across all waves.
//! Each caller keeps only its current calls in its own paged graph value.
use super::{DerivedReads, Emissions, ProducerStop};
use crate::schema::ProducerDefect;
use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};
use worth_exec::Work;
use worth_id::EntityId;
use worth_signal::{Joined, OnceFlightTable};
use worth_value::InlineBytes;

type Key = (EntityId, InlineBytes);
type Prior<'a> = dyn Fn(u32, EntityId) -> Result<Option<Emissions>, crate::Error> + Sync + 'a;

pub(crate) struct Shared<'a> {
    prior: &'a Prior<'a>,
    calls: Mutex<Calls>,
}

#[derive(Default)]
struct Calls {
    flights: OnceFlightTable<Key, InlineBytes, std::thread::ThreadId>,
    completed: BTreeMap<Key, InlineBytes>,
}

impl<'a> Shared<'a> {
    pub(crate) fn new(prior: &'a Prior<'a>) -> Self {
        Self {
            prior,
            calls: Mutex::default(),
        }
    }
}

impl DerivedReads<'_, '_> {
    /// The host supplies the entire canonical question and its bound pure
    /// implementation. A stop, even one caught inside the implementation,
    /// must be observed before any other caller can use the result.
    pub fn shared(
        &mut self,
        name: &'static str,
        input: InlineBytes,
        evaluate: impl FnOnce(&Work) -> Result<InlineBytes, ProducerStop>,
    ) -> Result<InlineBytes, ProducerStop> {
        self.enter_work()?;
        let key = (self.subject_scope()?, input);
        let Some(parent) = self.parent else {
            // A graph rebuilt outside publication has no opening head.
            let (answer, reusable) = self.compute_shared(name, evaluate)?;
            if reusable {
                self.emitted.shared.insert(key, answer.clone());
            }
            return Ok(answer);
        };
        let shared = parent.shared;
        let calls = || shared.calls.lock().unwrap_or_else(PoisonError::into_inner);
        let answer = loop {
            let mut table = calls();
            if let Some(value) = table.completed.get(&key) {
                break value.clone();
            }
            let flight = table
                .flights
                .join(&key, std::thread::current().id())
                .map_err(|_| self.defect(ProducerDefect::Undeclared))?;
            drop(table);
            match flight {
                Joined::Wait(landing) => {
                    if let Some(value) = landing.wait() {
                        break value;
                    }
                }
                Joined::Lead(ticket) => {
                    let (number, _) = self
                        .schema
                        .producer(self.output)
                        .ok_or(ProducerDefect::Undeclared)?;
                    let prior =
                        (shared.prior)(number, self.subject).map_err(|error| self.unread(error))?;
                    let value = if let Some(value) = prior.as_ref().and_then(|p| p.shared.get(&key))
                    {
                        value.clone()
                    } else {
                        let (value, reusable) = self.compute_shared(name, evaluate)?;
                        if !reusable {
                            return Ok(value);
                        }
                        value
                    };
                    let mut table = calls();
                    table.completed.insert(key.clone(), value.clone());
                    OnceFlightTable::land(&mut table.flights, ticket, Some(value.clone()));
                    break value;
                }
            }
        };
        self.enter_work()?;
        self.emitted.shared.insert(key, answer.clone());
        Ok(answer)
    }

    fn compute_shared(
        &mut self,
        name: &'static str,
        evaluate: impl FnOnce(&Work) -> Result<InlineBytes, ProducerStop>,
    ) -> Result<(InlineBytes, bool), ProducerStop> {
        let refusals = self.work().refusals();
        let before = refusals.seen();
        let result = self.with_work(|_, work| evaluate(work));
        self.schema.record_shared(name, result.is_err());
        let value = result?;
        // A handled refusal in a nested scope can depend on its budget.
        // Such a fallback is local to this caller.
        Ok((value, refusals.seen() == before))
    }
}
