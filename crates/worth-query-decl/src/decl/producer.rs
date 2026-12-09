//! Producers: derived nodes whose outputs the platform settles.

use worth_value::{TypeFingerprint, WorthBinaryValue};

use crate::{FieldId, SignalRef};

/// How a producer's output relates to its inputs. There is no default: the
/// choice decides caching and merge behaviour, so it is always declared.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Evaluation {
    /// A pure function of the current inputs; only these may be memoized in
    /// the content-addressed cache.
    Fresh,
    /// Depends on its own previous output; materialized, never cached by
    /// content.
    HistoryDependent,
    /// Settles only when branches merge.
    MergeOnly,
}

/// The fields a memoized reading depends on; edits to any other field never
/// invalidate it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MemoFootprint {
    fields: &'static [FieldId],
}

impl MemoFootprint {
    pub const fn new(fields: &'static [FieldId]) -> Self {
        assert!(
            !fields.is_empty(),
            "a memo footprint names at least one field"
        );
        Self { fields }
    }

    pub const fn fields(&self) -> &'static [FieldId] {
        self.fields
    }
}

/// The declaration of one producer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProducerDecl {
    name: &'static str,
    version: u16,
    evaluation: Evaluation,
    output: TypeFingerprint,
    reads: &'static [&'static str],
    memo: Option<MemoFootprint>,
    required: bool,
    coupled: &'static [&'static str],
}

impl ProducerDecl {
    pub const fn new<T: WorthBinaryValue>(
        name: &'static str,
        version: u16,
        evaluation: Evaluation,
    ) -> Self {
        Self {
            name,
            version,
            evaluation,
            output: T::FINGERPRINT,
            reads: &[],
            memo: None,
            required: false,
            coupled: &[],
        }
    }

    /// The entities, records and relations the producer reads.
    pub const fn reads(self, reads: &'static [&'static str]) -> Self {
        Self { reads, ..self }
    }

    /// Memoizes readings by `footprint`; only fresh producers may.
    pub const fn memo(self, footprint: MemoFootprint) -> Self {
        assert!(
            matches!(self.evaluation, Evaluation::Fresh),
            "a memo footprint needs `evaluation = fresh`: only pure producers use the content-addressed cache"
        );
        Self {
            memo: Some(footprint),
            ..self
        }
    }

    /// Settles in the same visible revision as every edit it depends on.
    pub const fn required(self) -> Self {
        assert!(
            !matches!(self.evaluation, Evaluation::MergeOnly),
            "a merge_only producer settles at merge, so it cannot be required on every edit"
        );
        Self {
            required: true,
            ..self
        }
    }

    /// Settles atomically with the named required producers.
    pub const fn coupled(self, coupled: &'static [&'static str]) -> Self {
        assert!(
            self.required,
            "declare `required` before coupling required outputs"
        );
        Self { coupled, ..self }
    }

    pub const fn name(&self) -> &'static str {
        self.name
    }

    pub const fn version(&self) -> u16 {
        self.version
    }

    pub const fn evaluation(&self) -> Evaluation {
        self.evaluation
    }

    pub const fn output(&self) -> TypeFingerprint {
        self.output
    }

    pub const fn read_set(&self) -> &'static [&'static str] {
        self.reads
    }

    pub const fn memo_footprint(&self) -> Option<MemoFootprint> {
        self.memo
    }

    pub const fn is_required(&self) -> bool {
        self.required
    }

    pub const fn coupled_with(&self) -> &'static [&'static str] {
        self.coupled
    }
}

/// A producer type, whose settled output is a [`WorthProducer::Output`].
// v2-guard: law-trait
pub trait WorthProducer: 'static {
    /// The persisted name, which [`ProducerDecl::name`] repeats.
    const NAME: &'static str;
    type Output: WorthBinaryValue;
    const PRODUCER: ProducerDecl;
    /// The settled output.
    const SIGNAL: SignalRef<Self::Output> = SignalRef::new(Self::NAME);
}
