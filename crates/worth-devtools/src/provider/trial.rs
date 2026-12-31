//! One check on one home: its disk, its clock and the sends it makes. The
//! home's own worker decides when to send and when to ask.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use worth_query_decl::Timestamp;
use worth_query_host::{Home, HomeId};
use worth_query_open::{CursorKey, HomeConfig, ManualClock, RamDisk, RamMedia};
use worth_query_ops::{HomeWorker, HomeWorkerBuilder, IdempotencyKey};

use super::observer::{Answer, Observer};
use super::{ProviderBench, ProviderCheck, ProviderFault, ProviderReport};
use crate::Error;

type HostResult<T> = Result<T, worth_query_host::Error>;

/// Passes the longest wait between two provider calls.
const PAUSE: Duration = Duration::from_secs(60);
/// More turns than the ledger gives one operation.
const TURNS: usize = 48;

/// What outlives a power loss.
pub(super) struct Bench<'a, B, O, S> {
    observer: &'a Observer<'a, B>,
    open: &'a O,
    send: &'a S,
    id: HomeId,
    disk: RamDisk,
    clock: Arc<ManualClock>,
    sent: usize,
}

impl<'a, B, O, S> Bench<'a, B, O, S> {
    pub(super) fn new(
        observer: &'a Observer<'a, B>,
        (run, check): (u64, ProviderCheck),
        (open, send): (&'a O, &'a S),
    ) -> Self {
        let check = match check {
            ProviderCheck::PlainSend => 1u64,
            ProviderCheck::DelayedSend => 2,
            ProviderCheck::QueuedSends => 3,
            ProviderCheck::LateDelivery => 4,
            ProviderCheck::CrashAfterSend => 5,
            ProviderCheck::CrashWhileQueued => 6,
            ProviderCheck::ParkedOperation => 7,
        };
        let id = (u128::from(run) << 64) | u128::from(check);
        Self {
            observer,
            open,
            send,
            id: HomeId::from_bytes(id.to_be_bytes()),
            disk: RamDisk::new(),
            clock: Arc::new(ManualClock::new(Timestamp::from_unix_micros(1))),
            sent: 0,
        }
    }
}

pub(super) struct Trial<'a, P: worth_query_decl::lowering::ProgramScope, B, O, S> {
    bench: Bench<'a, B, O, S>,
    home: Home<P>,
    worker: HomeWorker<'a, P>,
    /// The worker's first failure, which is the home's and not the provider's.
    trouble: Arc<Mutex<Option<String>>>,
}

impl<'a, P, B, O, S> Trial<'a, P, B, O, S>
where
    P: worth_query_decl::WorthProgram,
    B: ProviderBench,
    O: Fn(RamMedia, HomeConfig) -> HostResult<Home<P>>,
    S: Fn(&Home<P>, u64) -> HostResult<()>,
{
    pub(super) fn open(bench: Bench<'a, B, O, S>) -> Result<Self, Error> {
        let config = HomeConfig::new(bench.id, bench.clock.clone(), CursorKey::new([0; 32]));
        let home = (bench.open)(RamMedia::new(&bench.disk), config)?;
        let trouble = Arc::new(Mutex::new(None));
        let first = trouble.clone();
        let worker = HomeWorkerBuilder::new(&home)
            .fallback(bench.observer)
            .on_error(move |error| {
                let mut first = first.lock().unwrap_or_else(PoisonError::into_inner);
                first.get_or_insert_with(|| error.to_string());
            })
            .build()?;
        Ok(Self {
            bench,
            home,
            worker,
            trouble,
        })
    }

    pub(super) fn run(
        self,
        check: ProviderCheck,
        report: &mut ProviderReport,
    ) -> Result<(), Error> {
        match check {
            ProviderCheck::PlainSend => self.plain_send(),
            ProviderCheck::DelayedSend => {
                report.confirms_lost_replies = self.delayed_send()?;
                Ok(())
            }
            ProviderCheck::QueuedSends => {
                report.closes_queued_sends = self.queued_sends()?;
                Ok(())
            }
            ProviderCheck::LateDelivery => self.late_delivery(),
            ProviderCheck::CrashAfterSend => self.crash(false),
            ProviderCheck::CrashWhileQueued => self.crash(true),
            ProviderCheck::ParkedOperation => self.parked_operation(),
        }
    }

    /// The home as the disk kept it through a power loss.
    fn reopened(self) -> Result<Self, Error> {
        let Self {
            bench,
            home,
            worker,
            ..
        } = self;
        drop((worker, home));
        Self::open(bench)
    }

    /// At most one provider call, with every wait behind it.
    fn turn(&mut self) -> Result<(), Error> {
        let advanced = self.bench.clock.advance(PAUSE);
        advanced.map_err(worth_query_host::Error::from)?;
        self.worker.step()?;
        let mut trouble = self.trouble.lock().unwrap_or_else(PoisonError::into_inner);
        match trouble.take() {
            Some(trouble) => Err(Error::Unchecked(format!(
                "the home's worker failed: {trouble}"
            ))),
            None if self.bench.observer.operations() > self.bench.sent => Err(one_effect()),
            None => Ok(()),
        }
    }

    /// Commits effect `number` and sends it once, over a link that holds
    /// the send back if it is `held`.
    fn start(&mut self, number: u64, held: bool) -> Result<IdempotencyKey, Error> {
        (self.bench.send)(&self.home, number)?;
        self.bench.sent += 1;
        self.send(held)
    }

    /// Waits for the next send, whose operation it returns.
    fn send(&mut self, held: bool) -> Result<IdempotencyKey, Error> {
        if held {
            self.bench.observer.hold();
        }
        let before = self.bench.observer.sends().len();
        for _ in 0..TURNS {
            self.turn()?;
            if let Some(key) = self.bench.observer.sends().get(before) {
                self.still_held(key, held)?;
                return Ok(*key);
            }
        }
        Err(one_effect())
    }

    fn still_held(&self, key: &IdempotencyKey, held: bool) -> Result<(), Error> {
        if held && self.bench.observer.executions(key) > 0 {
            let misuse = "`hold_next_send` keeps the next send from the provider";
            return Err(Error::Unchecked(misuse.to_owned()));
        }
        Ok(())
    }

    /// Asks until the provider settles the last send or the ledger gives
    /// up. True when it proved that no send will execute.
    fn closed(&mut self, key: &IdempotencyKey) -> Result<bool, Error> {
        for _ in 0..TURNS {
            match self.bench.observer.answer(key) {
                Answer::Closed => return Ok(true),
                Answer::Executed | Answer::Failed => break,
                Answer::Unknown => self.turn()?,
            }
        }
        Ok(false)
    }

    /// Delivers what is held. A closed send must not execute now.
    fn deliver(&self, key: &IdempotencyKey, closed: bool) -> u64 {
        let before = self.bench.observer.executions(key);
        self.bench.observer.deliver();
        let after = self.bench.observer.executions(key);
        if closed && after > before {
            self.bench.observer.fault(ProviderFault::ClosedSendExecuted);
        }
        after
    }

    /// Sends and asks for as long as the ledger does. True when the
    /// provider says the operation executed.
    fn finish(&mut self, key: &IdempotencyKey) -> Result<bool, Error> {
        for _ in 0..TURNS {
            match self.bench.observer.answer(key) {
                Answer::Executed | Answer::Failed => break,
                Answer::Closed | Answer::Unknown => self.turn()?,
            }
        }
        self.bench.observer.executions(key);
        Ok(self.bench.observer.answer(key) == Answer::Executed)
    }

    /// Finishes an operation that no loss or open question holds back.
    fn must_complete(&mut self, key: &IdempotencyKey) -> Result<(), Error> {
        if !self.finish(key)? {
            self.bench.observer.fault(ProviderFault::Unsettled);
        }
        Ok(())
    }

    fn plain_send(mut self) -> Result<(), Error> {
        let key = self.start(0, false)?;
        self.must_complete(&key)
    }

    /// Whether the provider confirmed the send whose reply was lost.
    fn delayed_send(mut self) -> Result<bool, Error> {
        let key = self.start(0, true)?;
        if self.deliver(&key, false) == 0 {
            let misuse = "`deliver_held` brings a held send to the provider";
            return Err(Error::Unchecked(misuse.to_owned()));
        }
        self.finish(&key)
    }

    /// Whether the provider closed both sends.
    fn queued_sends(mut self) -> Result<bool, Error> {
        let key = self.start(0, true)?;
        let mut closed = self.closed(&key)?;
        if closed {
            self.send(true)?;
            closed = self.closed(&key)?;
        }
        self.deliver(&key, closed);
        if closed {
            self.must_complete(&key)?;
        } else {
            self.finish(&key)?;
        }
        Ok(closed)
    }

    fn late_delivery(mut self) -> Result<(), Error> {
        let key = self.start(0, true)?;
        if self.closed(&key)? {
            self.must_complete(&key)?;
        }
        self.deliver(&key, false);
        self.finish(&key)?;
        Ok(())
    }

    /// Loses power under a send that executed, or that is still `queued`.
    fn crash(mut self, queued: bool) -> Result<(), Error> {
        let observer = self.bench.observer;
        observer.lose_power(&self.bench.disk);
        // The answer cannot be recorded, so the turn may refuse.
        let refused = self.start(0, queued).err();
        let Some(key) = observer.sends().first().copied() else {
            return Err(refused.unwrap_or_else(one_effect));
        };
        self.still_held(&key, queued)?;
        let mut reopened = self.reopened()?;
        if queued {
            let closed = reopened.closed(&key)?;
            reopened.deliver(&key, closed);
        }
        reopened.finish(&key)?;
        Ok(())
    }

    /// Loses every answer about a queued send until the ledger parks its
    /// operation, then delivers it and sends another operation.
    fn parked_operation(mut self) -> Result<(), Error> {
        let parked = self.start(0, true)?;
        self.bench.observer.lose_answers(true);
        for _ in 0..TURNS {
            self.turn()?;
        }
        self.bench.observer.lose_answers(false);
        let closed = self.bench.observer.answer(&parked) == Answer::Closed;
        self.deliver(&parked, closed);
        let next = self.start(1, false)?;
        self.must_complete(&next)?;
        self.bench.observer.executions(&parked);
        Ok(())
    }
}

fn one_effect() -> Error {
    let misuse = "`send` commits one effect that its home may dispatch";
    Error::Unchecked(misuse.to_owned())
}
