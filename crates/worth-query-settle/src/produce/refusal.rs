//! What a producer callback returns when it has no output: evidence of its
//! own refusal type, or the platform's stop. A stop is never evidence.
use worth_query_decl::lowering::ProducerRefusal;
use worth_relational::ProducerDefect;

/// What the engine under a callback answers.
pub(super) type Engine<T> = Result<T, worth_relational::ProducerStop>;

/// Ends a callback the platform could not give an answer. Every read hands
/// one out and the settlement keeps why, so catching it changes nothing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProducerStop(pub(super) worth_relational::ProducerStop);

impl ProducerStop {
    pub(super) fn defect(defect: ProducerDefect) -> Self {
        Self(defect.into())
    }
}

/// Work of the callback's own stopped, such as a detached computation.
impl From<worth_exec::Error> for ProducerStop {
    fn from(stop: worth_exec::Error) -> Self {
        Self(stop.into())
    }
}

/// Why a callback has no output.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Unproduced<R = worth_query_decl::lowering::NoRefusal> {
    /// The producer's own answer: it has none for these inputs.
    Refused(R),
    Stopped(ProducerStop),
}

impl<R: ProducerRefusal> From<R> for Unproduced<R> {
    fn from(refusal: R) -> Self {
        Self::Refused(refusal)
    }
}

impl<R> From<ProducerStop> for Unproduced<R> {
    fn from(stop: ProducerStop) -> Self {
        Self::Stopped(stop)
    }
}

/// A value this build cannot encode, decode or address.
pub(super) fn codec<E>(_: E) -> ProducerDefect {
    ProducerDefect::Codec
}
