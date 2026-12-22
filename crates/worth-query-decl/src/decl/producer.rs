//! Producers: derived nodes whose outputs the platform settles.

use std::any::TypeId;

use worth_value::{TypeFingerprint, WorthBinaryValue};

use crate::{FieldDecl, FieldId, FieldRef, FieldType, WorthEntity, WorthRow};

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

/// How far a fresh producer's output is a function of what it read, which
/// decides when the tier-two cache may reuse it.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum Reproducibility {
    /// The same reads always produce the same output.
    #[default]
    Exact,
    /// The same reads and the caller's seed always produce the same output;
    /// the seed is part of every cache key.
    Seeded,
    /// The output observes something outside the home, so reuse is reuse
    /// of an earlier observation; it requires a fresh occurrence.
    Observational,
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

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Emission {
    name: &'static str,
    fields: &'static [FieldDecl],
    version: u16,
    previous: &'static ProducerDecl,
}

/// The declaration of one producer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProducerDecl {
    name: &'static str,
    version: u16,
    evaluation: Evaluation,
    output: TypeFingerprint,
    /// Tells apart types that encode alike. It holds for this process and
    /// is never stored.
    output_type: TypeId,
    reads: &'static [&'static str],
    linked: &'static [(crate::RelationDecl, FieldId)],
    // Const builders share their previous declaration, allowing any number
    // of targets without a fixed-size array on every scalar declaration.
    emission: Option<Emission>,
    memo: Option<MemoFootprint>,
    required: bool,
    rank: Option<(FieldId, FieldId, u16)>,
    automatic: bool,
    footprint: Option<&'static str>,
    upstream: &'static [&'static str],
    coupled: &'static [&'static str],
    reproducibility: Reproducibility,
    fresh_occurrence: bool,
}

impl ProducerDecl {
    pub const fn new<T: WorthBinaryValue + 'static>(
        name: &'static str,
        version: u16,
        evaluation: Evaluation,
    ) -> Self {
        Self {
            name,
            version,
            evaluation,
            output: T::FINGERPRINT,
            output_type: TypeId::of::<T>(),
            reads: &[],
            linked: &[],
            emission: None,
            memo: None,
            required: false,
            rank: None,
            footprint: None,
            automatic: false,
            upstream: &[],
            coupled: &[],
            reproducibility: Reproducibility::Exact,
            fresh_occurrence: false,
        }
    }

    /// Declares how reproducible the output is; only fresh producers reach
    /// the tier-two cache, so only they declare it. An observational
    /// producer requires a fresh occurrence.
    pub const fn reproducibility(self, reproducibility: Reproducibility) -> Self {
        assert!(
            matches!(self.evaluation, Evaluation::Fresh),
            "reproducibility is declared on `evaluation = fresh` producers: only they reach the tier-two cache"
        );
        Self {
            reproducibility,
            fresh_occurrence: self.fresh_occurrence
                || matches!(reproducibility, Reproducibility::Observational),
            ..self
        }
    }

    /// Every call runs the producer, even when a cached output would
    /// answer; the output is still recorded for later reuse.
    pub const fn require_fresh_occurrence(self) -> Self {
        assert!(
            matches!(self.evaluation, Evaluation::Fresh),
            "require_fresh_occurrence is declared on `evaluation = fresh` producers: only they reach the tier-two cache"
        );
        Self {
            fresh_occurrence: true,
            ..self
        }
    }

    /// The entities, records and relations the producer reads.
    pub const fn reads(self, reads: &'static [&'static str]) -> Self {
        Self { reads, ..self }
    }

    /// Typed cross-class input, separate from ordinary row access.
    pub const fn linked_field<R: crate::WorthRelation, T: FieldType, const I: u16>(
        field: FieldRef<R::To, T, I>,
    ) -> (crate::RelationDecl, FieldId) {
        (R::RELATION, field.id())
    }

    pub const fn linked(self, linked: &'static [(crate::RelationDecl, FieldId)]) -> Self {
        Self { linked, ..self }
    }

    pub const fn linked_inputs(&self) -> &'static [(crate::RelationDecl, FieldId)] {
        self.linked
    }

    /// Adds one entity or relation whose complete set this producer owns.
    pub const fn emits<E: WorthRow>(&'static self) -> Self {
        Self {
            emission: Some(Emission {
                name: E::ROW_NAME,
                fields: E::FIELDS,
                version: E::VERSION,
                previous: self,
            }),
            ..*self
        }
    }

    /// Names of all emitted entities and relations.
    pub fn emitted(&self) -> impl Iterator<Item = &'static str> {
        self.emitted_rows().map(|(name, _, _)| name)
    }

    pub(crate) fn emitted_rows(
        &self,
    ) -> impl Iterator<Item = (&'static str, &'static [FieldDecl], u16)> {
        std::iter::successors(self.emission, |e| e.previous.emission)
            .map(|e| (e.name, e.fields, e.version))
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

    /// Order a required output by a stored unsigned field within the
    /// subject's disclosure owner. An emitted subject can name its root's
    /// fields directly. Its stage must follow its writer. Without an explicit
    /// stage a keyed writer inherits the next stage by default. Register
    /// it with `HomeBuilder::produce_terminal_rows` to see all settled ranks
    /// instead. An indexed probe sees earlier stages through the subject's
    /// own rank, and its own stage only for strictly lower ranks.
    pub const fn ranked<E, O, const R: u16, const P: u16>(
        self,
        rank: FieldRef<E, u64, R>,
        owner: FieldRef<E, O, P>,
        stage: u16,
    ) -> Self
    where
        E: WorthEntity,
        O: FieldType,
    {
        assert!(
            self.required && matches!(self.evaluation, Evaluation::Fresh),
            "rank requires a fresh required producer"
        );
        assert!(
            E::ENTITY.disclosure_owner().is_some() && O::SHAPE.target().is_some(),
            "rank requires a disclosure owner"
        );
        Self {
            rank: Some((rank.id(), owner.id(), stage)),
            automatic: false,
            ..self
        }
    }

    /// Derive the stage from the emitting writers and named scalar inputs.
    pub const fn ranked_auto<E: WorthEntity, O: FieldType, const R: u16, const P: u16>(
        self,
        rank: FieldRef<E, u64, R>,
        owner: FieldRef<E, O, P>,
    ) -> Self {
        Self {
            automatic: true,
            ..self.ranked(rank, owner, 0)
        }
    }

    /// Project this root's stage from a strictly earlier required output.
    pub const fn footprint_from<S: WorthProducer>(self) -> Self {
        assert!(
            self.rank.is_some(),
            "a stage footprint needs a ranked producer"
        );
        Self {
            footprint: Some(S::NAME),
            ..self
        }
    }

    pub const fn footprint_source(&self) -> Option<&'static str> {
        self.footprint
    }

    /// Additional same-item dependencies on scalar producer outputs.
    pub const fn after(self, upstream: &'static [&'static str]) -> Self {
        Self { upstream, ..self }
    }

    pub const fn upstream(&self) -> &'static [&'static str] {
        self.upstream
    }

    pub const fn automatic_stage(&self) -> bool {
        self.automatic
    }

    /// The authored rank field, partition field and stage (zero before inference).
    pub const fn rank(&self) -> Option<(FieldId, FieldId, u16)> {
        self.rank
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

    /// Whether the output declared is `T` itself, not a type of its
    /// encoding.
    pub(crate) fn hands_over<T: 'static>(&self) -> bool {
        self.output_type == TypeId::of::<T>()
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

    pub const fn reproducibility_posture(&self) -> Reproducibility {
        self.reproducibility
    }

    /// Whether every call must run the producer rather than reuse a cached
    /// output.
    pub const fn requires_fresh_occurrence(&self) -> bool {
        self.fresh_occurrence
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
    type Output: WorthBinaryValue + 'static;
    const PRODUCER: ProducerDecl;
}

/// The typed prerequisite named by `footprint = Source` on a ranked producer.
// v2-guard: law-trait
pub trait StageFootprint: WorthProducer {
    type Source: WorthProducer;
}

/// A declared target of the producer's complete keyed output.
// v2-guard: law-trait
pub trait Emits<E>: WorthProducer {}
