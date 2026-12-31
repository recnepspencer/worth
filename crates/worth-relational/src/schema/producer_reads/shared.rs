//! A flight shares computation across the settlement, never payment.
//! Each caller keeps only its current calls in its own paged graph value.
use super::{DerivedReads, Emissions, ProducerStop};
use crate::schema::ProducerDefect;
use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};
use worth_exec::{ChargedBytes, MeasuredCost, Usage, Work};
use worth_id::EntityId;
use worth_signal::{Joined, OnceFlightTable, OnceFlightTicket};
use worth_value::{
    ColumnReader, ColumnWriter, Error, InlineBytes, TypeFingerprint, WorthBinaryValue,
};

pub(crate) type Key = (EntityId, InlineBytes);
type Prior<'a> = dyn Fn(u32, EntityId) -> Result<Option<Emissions>, crate::Error> + Sync + 'a;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Answer {
    value: InlineBytes,
    cost: MeasuredCost,
}

impl WorthBinaryValue for Answer {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("worth.shared_answer", 2);
    const MIN_WIRE_BYTES: usize = InlineBytes::MIN_WIRE_BYTES + 40;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        let spent = self.cost.spent();
        let peak = self.cost.peak();
        out.write(&self.value)?;
        out.write(&spent.work_units())?;
        out.write(&spent.span_units())?;
        out.write(&spent.charged_bytes().get())?;
        out.write(&peak.units)?;
        out.write(&peak.bytes.get())
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        let value = input.read()?;
        let units = input.read()?;
        let span = input.read()?;
        let spent = Usage {
            units,
            bytes: ChargedBytes::new(input.read()?),
        };
        let peak = Usage {
            units: input.read()?,
            bytes: ChargedBytes::new(input.read()?),
        };
        let cost =
            MeasuredCost::from_recorded(spent, span, peak).map_err(|_| Error::NonCanonical {
                reason: "invalid shared work span or peak demand",
            })?;
        Ok(Self { value, cost })
    }
}

pub(crate) struct Shared<'a> {
    prior: &'a Prior<'a>,
    calls: Mutex<Calls>,
}

#[derive(Default)]
struct Calls {
    flights: OnceFlightTable<Key, Answer, std::thread::ThreadId>,
    completed: BTreeMap<Key, Answer>,
}

enum Flight {
    Ready(Answer),
    Lead(OnceFlightTicket<Key>),
}

impl<'a> Shared<'a> {
    pub(crate) fn new(prior: &'a Prior<'a>) -> Self {
        Self {
            prior,
            calls: Mutex::default(),
        }
    }

    pub(crate) fn offer(&self, rows: &Emissions) {
        let mut table = self.calls.lock().unwrap_or_else(PoisonError::into_inner);
        table.completed.extend(rows.shared.iter().cloned());
    }

    fn join(&self, key: &Key, work: &Work) -> Result<Flight, ProducerStop> {
        let waiter = std::thread::current().id();
        loop {
            let mut table = self.calls.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(answer) = table.completed.get(key) {
                return Ok(Flight::Ready(answer.clone()));
            }
            // The only rejected join is a cyclic wait on this worker.
            let joined = table
                .flights
                .join(key, waiter)
                .map_err(|_| ProducerDefect::OutOfOrder)?;
            drop(table);
            match joined {
                Joined::Wait(landing) => {
                    let answer = landing.wait_cancellable(work.cancellation(), || {
                        let mut table = self.calls.lock().unwrap_or_else(PoisonError::into_inner);
                        table.flights.unwait(key, waiter, &landing);
                    })?;
                    if let Some(answer) = answer {
                        return Ok(Flight::Ready(answer));
                    }
                }
                Joined::Lead(ticket) => return Ok(Flight::Lead(ticket)),
            }
        }
    }

    fn complete(&self, ticket: OnceFlightTicket<Key>, answer: &Answer) {
        let mut table = self.calls.lock().unwrap_or_else(PoisonError::into_inner);
        table.completed.insert(ticket.key().clone(), answer.clone());
        OnceFlightTable::land(&mut table.flights, ticket, Some(answer.clone()));
    }
}

impl DerivedReads<'_, '_> {
    /// Only this caller's own opening entry has already paid. A speculative
    /// leader may lose its entire ledger, so every other hit pays anew.
    pub fn shared(
        &mut self,
        name: &'static str,
        input: InlineBytes,
        evaluate: impl FnOnce(&Work) -> Result<InlineBytes, ProducerStop>,
    ) -> Result<InlineBytes, ProducerStop> {
        self.enter_work()?;
        let key = (self.subject_scope()?, input);
        let mut lead = None;
        let mut own = false;
        let retained = if let Some(parent) = self.parent {
            let shared = parent.shared;
            let (number, _) = self
                .schema
                .producer(self.output)
                .ok_or(ProducerDefect::Undeclared)?;
            let prior = (shared.prior)(number, self.subject).map_err(|error| self.unread(error))?;
            if let Some(value) = prior.as_ref().and_then(|rows| rows.shared.get(&key)) {
                own = true;
                Some(value.clone())
            } else {
                match self.with_work(|_, work| shared.join(&key, work))? {
                    Flight::Ready(answer) => Some(answer),
                    Flight::Lead(ticket) => {
                        lead = Some((shared, ticket));
                        None
                    }
                }
            }
        } else {
            None
        };

        let ran_here = retained.is_none();
        let answer = if let Some(answer) = retained {
            answer
        } else {
            let result = self.with_work(|_, work| work.measure(evaluate));
            self.schema.record_shared(name, result.is_err());
            let (value, cost) = result?;
            let Some(cost) = cost else {
                // A fallback after a handled scope refusal is local to this caller.
                return Ok(value);
            };
            let answer = Answer { value, cost };
            if let Some((shared, ticket)) = lead {
                shared.complete(ticket, &answer);
            }
            answer
        };
        if crate::kernel::shared_eval_charge(own, ran_here) {
            self.with_work(|_, work| Ok(work.charge_recorded(answer.cost)?))?;
        }
        self.enter_work()?;
        let value = answer.value.clone();
        self.emitted.shared.insert(key, answer);
        Ok(value)
    }
}
