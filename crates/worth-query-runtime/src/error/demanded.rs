//! What a recipe without an answer ended with, and what its caller may do
//! about it. A stop ends every recipe around it, whoever handles it.
use worth_exec::ExecutionStop;
use worth_query_decl::lowering::NoRefusal;

use super::{Error, ErrorInner};

/// Why a recipe did not answer.
#[derive(Clone, Debug)]
pub enum Demanded<R = NoRefusal> {
    /// The recipe declines its question, in the refusal it declares. Every
    /// run on this snapshot repeats it.
    Refused(R),
    /// The request met its budget or was cancelled, or a callback panicked.
    Stopped(ExecutionStop),
    /// The home refused, or a read did, even one the callback handled.
    Host(Error),
}

impl<R> From<Error> for Demanded<R> {
    fn from(error: Error) -> Self {
        match error
            .interruption()
            .and_then(super::Interruption::execution_stop)
        {
            Some(stop) => Self::Stopped(stop),
            None => Self::Host(error),
        }
    }
}

impl<R> From<worth_exec::Error> for Demanded<R> {
    fn from(stop: worth_exec::Error) -> Self {
        Self::Stopped(stop.stop())
    }
}

impl<R> From<worth_query_decl::Error> for Demanded<R> {
    fn from(error: worth_query_decl::Error) -> Self {
        Self::Host(error.into())
    }
}

impl<R> From<worth_value::Error> for Demanded<R> {
    fn from(error: worth_value::Error) -> Self {
        Self::Host(error.into())
    }
}

impl From<Demanded<NoRefusal>> for Error {
    fn from(demanded: Demanded<NoRefusal>) -> Self {
        match demanded {
            Demanded::Refused(never) => match never {},
            Demanded::Stopped(stop) => Self::from_inner(ErrorInner::DemandStopped(stop)),
            Demanded::Host(error) => error,
        }
    }
}

impl Demanded<NoRefusal> {
    /// The same, for a caller that declares a refusal of its own.
    pub fn widen<R>(self) -> Demanded<R> {
        match self {
            Self::Refused(never) => match never {},
            Self::Stopped(stop) => Demanded::Stopped(stop),
            Self::Host(error) => Demanded::Host(error),
        }
    }
}

impl<R> Demanded<R> {
    /// The stop that ended the demand, if one did.
    pub fn stop(&self) -> Option<ExecutionStop> {
        match self {
            Self::Stopped(stop) => Some(*stop),
            Self::Refused(_) | Self::Host(_) => None,
        }
    }
}
