//! A producer's own refusal, as a failed commit reports it.
use worth_query_decl::lowering::WorthProducer;

use super::Error;

/// The refusal that stopped a commit, under the producer that made it.
/// Its reader may be another producer; the author never changes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RefusedProducer(worth_relational::RefusedProducer);

impl RefusedProducer {
    pub(crate) fn new(refused: worth_relational::RefusedProducer) -> Self {
        Self(refused)
    }

    pub fn producer(&self) -> &'static str {
        self.0.label.producer
    }

    pub fn subject(&self) -> worth_id::EntityId {
        self.0.subject
    }

    /// The evidence, if `W` at its declared version refused. Evidence that
    /// is not of `W`'s refusal type is an error, never another answer.
    pub fn of<W: WorthProducer>(&self) -> Option<Result<W::Refusal, Error>> {
        let same =
            W::PRODUCER.name() == self.0.label.producer && W::PRODUCER.version() == self.0.version;
        same.then(|| self.0.refusal.decode().map_err(Error::from))
    }
}
