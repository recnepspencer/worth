//! A callback ends in one of two ways: it refuses in its own domain, or it
//! stops because the platform could not give it an answer. The evaluation
//! latches every stop but an absence, so catching one never turns it into
//! an output.
use std::collections::BTreeSet;
use std::sync::Arc;

use worth_id::{EntityId, SchemaAspectId};
use worth_value::{
    decode_admitted, encode_column, ColumnReader, ColumnWriter, DecodeBudget, InlineBytes,
    TypeFingerprint, WorthBinaryValue,
};

use super::{DerivedReads, Pending};
use crate::schema::ProducerDefect;

/// Ends a callback without an answer. The evaluation keeps the reason a
/// read gives, whatever the callback makes of this.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProducerStop(Cause);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Cause {
    /// The evaluation already holds why.
    Latched,
    /// Work outside the evaluation stopped the callback.
    Local(worth_exec::Error),
    Defect(ProducerDefect),
}

impl ProducerStop {
    /// Whether a callback may answer in spite of this stop: what a row or a
    /// name lacks is a fact of the data, and a hidden one lacks the same.
    pub fn answerable(&self) -> bool {
        matches!(self.0, Cause::Defect(ProducerDefect::MissingRow))
    }
}

impl From<worth_exec::Error> for ProducerStop {
    fn from(stop: worth_exec::Error) -> Self {
        Self(Cause::Local(stop))
    }
}

impl From<ProducerDefect> for ProducerStop {
    fn from(defect: ProducerDefect) -> Self {
        Self(Cause::Defect(defect))
    }
}

/// A producer's domain refusal as the graph holds it: one framed column of
/// its declared refusal type, opened only once its author is disclosed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Refusal(InlineBytes);

impl Refusal {
    /// A refusal is evidence, not output.
    pub const MAXIMUM_BYTES: usize = 4096;

    pub fn encode<R: WorthBinaryValue>(refusal: &R) -> Result<Self, ProducerStop> {
        let column = encode_column(refusal).map_err(|_| ProducerDefect::Codec)?;
        let bytes = column.into_vec();
        if bytes.len() > Self::MAXIMUM_BYTES {
            return Err(ProducerDefect::RefusalTooLarge { bytes: bytes.len() }.into());
        }
        Ok(Self(
            InlineBytes::try_new(bytes).map_err(|_| ProducerDefect::Codec)?,
        ))
    }

    /// Refuses the bytes of any other type or layout.
    pub fn decode<R: WorthBinaryValue>(&self) -> Result<R, worth_value::Error> {
        decode_admitted(self.0.as_bytes(), DecodeBudget::STORED)
    }
}

/// A store keeps the framed column unopened.
impl WorthBinaryValue for Refusal {
    const FINGERPRINT: TypeFingerprint =
        TypeFingerprint::__derived_new("worth.producer_refusal", 1)
            .__derived_field("column", InlineBytes::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = InlineBytes::MIN_WIRE_BYTES;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), worth_value::Error> {
        out.write(&self.0)
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, worth_value::Error> {
        let column: InlineBytes = input.read()?;
        if column.as_bytes().len() > Self::MAXIMUM_BYTES {
            return Err(worth_value::Error::OutOfRange {
                what: "producer refusal bytes",
            });
        }
        Ok(Self(column))
    }
}

/// Why a callback gave no output.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Unproduced {
    Refused(Refusal),
    Stopped(ProducerStop),
}

impl From<ProducerStop> for Unproduced {
    fn from(stop: ProducerStop) -> Self {
        Self::Stopped(stop)
    }
}

impl From<ProducerDefect> for Unproduced {
    fn from(defect: ProducerDefect) -> Self {
        Self::Stopped(defect.into())
    }
}

/// The output that failed. A reader of a failed output keeps its author.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Author {
    pub(crate) subject: EntityId,
    pub(crate) output: SchemaAspectId,
}

/// What a reader must see before it is told why the author failed. The rows
/// a keyed child is computed from disclose what it settles, so they disclose
/// its failure too, and a restricted payload's policy covers why there is
/// none. Any other output names none, and its subject alone discloses it.
#[derive(Clone, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) struct Disclosers {
    pub(crate) rows: BTreeSet<EntityId>,
    pub(crate) payload: Option<SchemaAspectId>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ProducerFailure {
    pub(crate) author: Author,
    pub(crate) disclosers: Disclosers,
    pub(crate) fault: Fault,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum Fault {
    /// The request was stopped or passed its budget while the producer ran.
    /// The graph refuses the evaluation with the same stop, so no node ever
    /// holds this and nothing stores it.
    Stopped(worth_exec::Error),
    /// An unreadable input. Keep the failure on its output until disclosure.
    Store(Arc<worth_store::Error>),
    ReachIncomplete(&'static str, crate::TraversalLimit),
    Undisclosed,
    Defect(ProducerDefect),
    Refused(Refusal),
}

impl Fault {
    /// The interruption, if this is one rather than an answer.
    pub(crate) fn stop(&self) -> Option<crate::Error> {
        match self {
            Self::Stopped(stop) => Some(crate::Error::Exec(*stop)),
            Self::Store(fault) => Some((**fault).clone().into()),
            Self::ReachIncomplete(..) | Self::Undisclosed | Self::Defect(_) | Self::Refused(_) => {
                None
            }
        }
    }
}

impl ProducerFailure {
    /// Whether other prior slots or a warmer attempt may decide otherwise. An
    /// illegal order is a fact of the program, and nothing answers a stop.
    pub(crate) fn revisable(&self) -> bool {
        match &self.fault {
            Fault::Refused(_) => true,
            Fault::Defect(defect) => *defect != ProducerDefect::OutOfOrder,
            Fault::Stopped(_)
            | Fault::Store(_)
            | Fault::ReachIncomplete(..)
            | Fault::Undisclosed => false,
        }
    }

    /// Whether the failure stands even while an input is still pending.
    fn precedes_waits(&self) -> bool {
        match &self.fault {
            Fault::Stopped(_)
            | Fault::Store(_)
            | Fault::ReachIncomplete(..)
            | Fault::Undisclosed => true,
            Fault::Defect(_) | Fault::Refused(_) => false,
        }
    }

    /// An interruption outranks a withheld input, which outranks a refusal.
    /// The first of a rank stands.
    fn outranks(&self, held: &Self) -> bool {
        let rank = |failure: &Self| match &failure.fault {
            Fault::Stopped(_) | Fault::Store(_) | Fault::ReachIncomplete(..) => 0,
            Fault::Undisclosed => 1,
            Fault::Defect(_) | Fault::Refused(_) => 2,
        };
        rank(self) < rank(held)
    }
}

/// What a callback cannot catch: every failure of its reads, and a wait.
#[derive(Default)]
pub(super) struct Latches {
    failure: Option<ProducerFailure>,
    pending: Option<Pending>,
}

impl Latches {
    pub(super) fn unreadable(&self) -> bool {
        matches!(&self.failure, Some(held) if matches!(held.fault, Fault::Store(_)))
    }

    /// Whether another run over other prior slots could still answer.
    pub(super) fn revisable(&self) -> bool {
        self.pending.is_none() && (self.failure.as_ref()).is_none_or(ProducerFailure::revisable)
    }

    pub(super) fn is_refused(&self) -> bool {
        self.failure.is_some()
    }

    pub(super) fn settle(self) -> Result<Option<ProducerFailure>, Pending> {
        match (self.failure, self.pending) {
            (Some(failure), Some(_)) if failure.precedes_waits() => Ok(Some(failure)),
            (_, Some(wait)) => Err(wait),
            (failure, None) => Ok(failure),
        }
    }
}

impl DerivedReads<'_, '_> {
    /// Engine only: what this keyed child settles is disclosed by `rows`,
    /// and by the policy of the row's payload if it is `restricted`. Say so
    /// before the child reads anything, for a failure is told to no one else.
    pub fn disclosed_by(&mut self, rows: BTreeSet<EntityId>, restricted: bool) {
        let producer = self.schema.producer(self.output);
        let pairs = producer.and_then(|(_, decl)| decl.pair_inputs());
        let payload = pairs.and_then(|pairs| pairs.payload);
        self.disclosers = Disclosers {
            rows,
            payload: payload.filter(|_| restricted),
        };
    }

    /// A failure of this output's own.
    pub(super) fn failure(&self, fault: Fault) -> ProducerFailure {
        ProducerFailure {
            author: Author {
                subject: self.subject,
                output: self.output,
            },
            disclosers: self.disclosers.clone(),
            fault,
        }
    }

    /// A stop the work already met came before `failure`, even if the
    /// callback handled it.
    pub(super) fn latch(&mut self, failure: ProducerFailure) -> ProducerStop {
        let failure = match self.reads.work().first_stop() {
            Some(stop) if self.latches.failure.is_none() => self.failure(Fault::Stopped(stop)),
            Some(_) | None => failure,
        };
        let held = self.latches.failure.as_ref();
        if held.is_none_or(|held| failure.outranks(held)) {
            // The graph keeps its first failure too, so it learns only of a
            // stop that stands.
            if let Fault::Stopped(stop) = failure.fault {
                self.reads.stop(stop);
            }
            self.latches.failure = Some(failure);
        }
        ProducerStop(Cause::Latched)
    }

    pub(super) fn fail(&mut self, fault: Fault) -> ProducerStop {
        let failure = self.failure(fault);
        self.latch(failure)
    }

    /// Refuses the output for a broken contract, even if the callback
    /// catches a stop that it may not answer.
    pub fn defect(&mut self, defect: ProducerDefect) -> ProducerStop {
        let stop = ProducerStop::from(defect);
        if stop.answerable() {
            return stop;
        }
        self.fail(Fault::Defect(defect))
    }

    /// Latches a defect found beside the reads, so that catching its stop
    /// changes nothing.
    pub fn hold(&mut self, stop: ProducerStop) -> ProducerStop {
        match stop.0 {
            Cause::Defect(defect) => self.defect(defect),
            Cause::Latched | Cause::Local(_) => stop,
        }
    }

    /// Latches what lent work ended with. Its stop is the request's own, or
    /// else of a scope nested in it, which was the callback's to handle.
    pub(super) fn end_work(&mut self, stop: ProducerStop) -> ProducerStop {
        match stop.0 {
            Cause::Local(_) => {
                let fault = self.stopped(stop);
                self.fail(fault)
            }
            Cause::Defect(_) | Cause::Latched => self.hold(stop),
        }
    }

    /// Stops the callback for what the evaluation already holds.
    pub(super) fn latched(&self) -> ProducerStop {
        ProducerStop(Cause::Latched)
    }

    /// An error of the engine under a read: an interruption keeps its kind.
    pub(super) fn fault(&mut self, error: crate::Error, defect: ProducerDefect) -> ProducerStop {
        if let crate::Error::Exec(stop) = error {
            self.fail(Fault::Stopped(stop))
        } else if let crate::Error::Store(fault) = error {
            self.unavailable(fault)
        } else if let crate::Error::CorruptBlob { chunk } = error {
            self.unavailable(worth_store::Error::ChunkCorrupt { chunk })
        } else {
            self.defect(defect)
        }
    }

    pub(super) fn unavailable(&mut self, fault: worth_store::Error) -> ProducerStop {
        self.fail(Fault::Store(Arc::new(fault)))
    }

    pub(super) fn record<T>(&mut self, read: Result<T, Pending>) -> Result<T, ProducerStop> {
        read.map_err(|wait| {
            self.latches.pending.get_or_insert(wait);
            ProducerStop(Cause::Latched)
        })
    }

    /// What `stop` ends this evaluation with, once nothing is latched. A stop
    /// of other work is the request's own only if that is stopped too.
    pub(super) fn stopped(&mut self, stop: ProducerStop) -> Fault {
        match stop.0 {
            Cause::Defect(defect) => Fault::Defect(defect),
            Cause::Latched => Fault::Defect(ProducerDefect::LocalStopEscaped),
            Cause::Local(_) => match self.reads.settle_work() {
                Err(stop) => Fault::Stopped(stop),
                Ok(()) => Fault::Defect(ProducerDefect::LocalStopEscaped),
            },
        }
    }
}
