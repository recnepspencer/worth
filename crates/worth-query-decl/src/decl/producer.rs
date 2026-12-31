//! Producers: derived nodes whose outputs the platform settles.

use std::any::TypeId;

use worth_value::{TypeFingerprint, WorthBinaryValue};

use crate::decl::Read;
use crate::decl::WorthEntity;
use crate::field::FieldType;
use crate::row::FieldRef;
use crate::{row::FieldDecl, row::FieldId};

mod inputs;
pub use inputs::ClassifiedInputs;

/// How far a fresh producer's output is a function of what it read, which
/// decides when the tier-two cache may reuse it.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum Reproducibility {
    /// The same reads always produce the same output.
    #[default]
    Exact,
    /// The output observes something outside the home, so reuse is reuse
    /// of an earlier observation; it requires a fresh occurrence.
    Observational,
}

/// The fields a memoized producer may read. Only observed fields become dependencies.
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
    output: TypeFingerprint,
    /// Tells apart types that encode alike. It holds for this process and
    /// is never stored.
    output_type: TypeId,
    pub(crate) structural_output: bool,
    shared: &'static [SharedDecl],
    labels: &'static [FieldId],
    reads: &'static [Read],
    subject: Option<crate::decl::EntityDecl>,
    pub(crate) group: Option<&'static crate::decl::GroupDecl>,
    // Const builders share their previous declaration, allowing any number
    // of targets without a fixed-size array on every scalar declaration.
    targets: &'static [crate::decl::EntityDecl],
    emission: Option<Emission>,
    memo: Option<MemoFootprint>,
    rank: Option<(FieldId, FieldId)>,
    global: Option<&'static str>,
    footprint: Option<crate::decl::ProducerRef>,
    reproducibility: Reproducibility,
    fresh_occurrence: bool,
    question: Option<TypeId>,
    publishes: Option<FieldId>,
}

impl ProducerDecl {
    pub const fn new<T: WorthBinaryValue + 'static>(name: &'static str, version: u16) -> Self {
        Self {
            name,
            version,
            output: T::FINGERPRINT,
            output_type: TypeId::of::<T>(),
            structural_output: false,
            shared: &[],
            labels: &[],
            reads: &[],
            subject: None,
            group: None,
            emission: None,
            targets: &[],
            memo: None,
            rank: None,
            footprint: None,
            global: None,
            reproducibility: Reproducibility::Exact,
            fresh_occurrence: false,
            question: None,
            publishes: None,
        }
    }

    /// Names the question an installed recipe answers. The home refuses to
    /// open until exactly one recipe is registered for it.
    pub const fn question<Q: WorthQuestion>(self) -> Self {
        assert!(
            self.subject.is_none(),
            "a settled producer cannot answer a question"
        );
        Self {
            question: Some(TypeId::of::<Q>()),
            ..self
        }
    }

    /// Whether an installed recipe answers this producer.
    pub const fn is_asked(&self) -> bool {
        self.question.is_some()
    }

    /// Whether `Q` is the question declared.
    pub fn asks<Q: WorthQuestion>(&self) -> bool {
        self.question == Some(TypeId::of::<Q>())
    }

    /// Names the field that represents this answer in causal inspection,
    /// on the row [`WorthQuestion::about`] names. This writes no field.
    pub const fn publishes(self, field: FieldId) -> Self {
        assert!(
            self.question.is_some(),
            "publishes names the output of an installed question"
        );
        Self {
            publishes: Some(field),
            ..self
        }
    }

    pub const fn published_field(&self) -> Option<FieldId> {
        self.publishes
    }

    #[doc(hidden)]
    pub const fn __derived_output(self, structural_output: bool) -> Self {
        Self {
            structural_output,
            ..self
        }
    }

    pub const fn shares(self, shared: &'static [SharedDecl]) -> Self {
        assert!(
            self.subject.is_some(),
            "only settled producers share closed inputs"
        );
        Self { shared, ..self }
    }

    pub const fn shared(&self) -> &'static [SharedDecl] {
        self.shared
    }

    pub const fn labels(self, labels: &'static [FieldId]) -> Self {
        Self { labels, ..self }
    }

    pub const fn label_fields(&self) -> &'static [FieldId] {
        self.labels
    }

    /// Declares how reproducible the output is; only fresh producers reach
    /// the tier-two cache, so only they declare it. An observational
    /// producer requires a fresh occurrence.
    pub const fn reproducibility(self, reproducibility: Reproducibility) -> Self {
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
        Self {
            fresh_occurrence: true,
            ..self
        }
    }

    /// The entities, records and relations the producer reads.
    pub const fn reads(self, reads: &'static [Read]) -> Self {
        Self { reads, ..self }
    }

    /// Adds one entity or relation whose complete set this producer owns.
    pub const fn emits<E: crate::decl::__Emission<Allowed = crate::decl::Openness<true>>>(
        &'static self,
    ) -> Self {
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

    pub const fn targets(self, targets: &'static [crate::decl::EntityDecl]) -> Self {
        Self { targets, ..self }
    }

    pub const fn target_set(&self) -> &'static [crate::decl::EntityDecl] {
        self.targets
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

    /// Limits direct field reads to `footprint`. Only fresh producers may memoize.
    pub const fn memo(self, footprint: MemoFootprint) -> Self {
        Self {
            memo: Some(footprint),
            ..self
        }
    }

    /// Sets the field-only memo ceiling when `fields` is non-empty.
    pub const fn memo_if_nonempty(self, fields: &'static [FieldId]) -> Self {
        if fields.is_empty() {
            self
        } else {
            self.memo(MemoFootprint::new(fields))
        }
    }

    pub const fn subject<S: crate::decl::WorthSubject>(self) -> Self {
        Self {
            subject: Some(S::Input::ENTITY),
            group: S::GROUP.as_ref(),
            ..self
        }
    }

    pub const fn subject_entity(&self) -> Option<crate::decl::EntityDecl> {
        self.subject
    }

    /// Order a required output by a stored unsigned field within the
    /// subject's disclosure owner. For an independently authored child,
    /// name its required reference to a co-disclosed ranked parent as
    /// the owner and the parent's position as the rank, for example
    /// `rank = Booking::POSITION, owner = Task::BOOKING`. Both tables
    /// must share a disclosure owner. Siblings sort by identity within
    /// a rank and `earlier()` excludes that entire rank.
    ///
    /// An emitted subject can name its root's fields directly. Leave it
    /// unranked to see all settled ranks. A ranked probe sees earlier
    /// levels through the subject's rank and a recursive input only at
    /// strictly lower ranks.
    pub const fn ranked<E, C: WorthEntity, O, const R: u16, const P: u16>(
        self,
        rank: FieldRef<E, u64, R>,
        owner: FieldRef<C, O, P>,
    ) -> Self
    where
        E: WorthEntity,
        O: FieldType,
    {
        assert!(
            self.is_required(),
            "rank requires a fresh required producer"
        );
        assert!(
            E::ENTITY.disclosure_owner().is_some() && O::SHAPE.target().is_some(),
            "rank requires a disclosure owner"
        );
        Self {
            rank: Some((rank.id(), owner.id())),
            ..self
        }
    }

    pub const fn memo_footprint(&self) -> Option<MemoFootprint> {
        self.memo
    }

    pub const fn is_required(&self) -> bool {
        self.subject.is_some()
    }

    pub const fn reproducibility_posture(&self) -> Reproducibility {
        self.reproducibility
    }

    /// Whether every call must run the producer rather than reuse a cached
    /// output.
    pub const fn requires_fresh_occurrence(&self) -> bool {
        self.fresh_occurrence
    }
}

/// A producer type, whose settled output is a [`WorthProducer::Output`].
// v2-guard: law-trait
pub trait WorthProducer: 'static {
    /// Domain evidence, or NoRefusal when the declaration omits it.
    type Refusal: crate::refusal::ProducerRefusal;
    type Output: WorthBinaryValue + 'static;
    const PRODUCER: ProducerDecl;
}

/// A declared target of the producer's complete keyed output.
// v2-guard: law-trait
pub trait Emits<E>: WorthProducer {}

/// Canonical inputs to an installed recipe, including any seed it runs
/// with. A question may describe a subject, but that identity grants no
/// permission to read it.
// v2-guard: law-trait
pub trait WorthQuestion: WorthBinaryValue + Send + Sync + 'static {
    /// The one row this question concerns, where it has one.
    fn about(&self) -> Option<worth_id::EntityId> {
        None
    }
}

/// A domain refusal is a deterministic answer. Platform failures travel
/// separately through the host's Result.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Answer<T, R> {
    Answered(T),
    Declined(R),
}

/// A fresh producer answered by one recipe installed on a home. Derived by
/// `WorthRecipe` with `question = MyQuestion`.
#[diagnostic::on_unimplemented(
    note = "declare a WorthRecipe with `question = ...` (or `#[worth_query_host::recipe]`) and list it in `declare: [...]`"
)]
// v2-guard: law-trait
pub trait WorthRecipe: WorthProducer {
    type Question: WorthQuestion;
}

/// The complete input of a pure calculation shared by settled writers.
/// Its binary namespace identifies the calculation. Bump VERSION when
/// its meaning changes. An output can include a deterministic refusal.
// v2-guard: law-trait
pub trait WorthShared: WorthBinaryValue + 'static {
    type Output: WorthBinaryValue + 'static;
    const VERSION: u16;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
// v2-guard: plain-data
pub struct SharedDecl {
    pub input: TypeFingerprint,
    pub output: TypeFingerprint,
    pub version: u16,
    implementation: TypeId,
}

impl SharedDecl {
    pub const fn of<Q: WorthShared>() -> Self {
        assert!(
            Q::VERSION != 0,
            "a shared evaluation needs a positive version"
        );
        Self {
            input: Q::FINGERPRINT,
            output: Q::Output::FINGERPRINT,
            version: Q::VERSION,
            implementation: TypeId::of::<Q>(),
        }
    }
}

mod dependencies;
