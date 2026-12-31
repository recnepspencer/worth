//! Producers: derived nodes whose outputs the platform settles.

use std::any::TypeId;

use worth_value::{TypeFingerprint, WorthBinaryValue};

use crate::Read;
use crate::{FieldDecl, FieldId, FieldRef, FieldType, WorthEntity};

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
    evaluation: Evaluation,
    output: TypeFingerprint,
    /// Tells apart types that encode alike. It holds for this process and
    /// is never stored.
    output_type: TypeId,
    pub(crate) structural_output: bool,
    shared: &'static [SharedDecl],
    labels: &'static [FieldId],
    reads: &'static [Read],
    subject: Option<crate::EntityDecl>,
    pub(crate) group: Option<&'static crate::GroupDecl>,
    // Const builders share their previous declaration, allowing any number
    // of targets without a fixed-size array on every scalar declaration.
    targets: &'static [crate::EntityDecl],
    emission: Option<Emission>,
    memo: Option<MemoFootprint>,
    rank: Option<(FieldId, FieldId)>,
    global: Option<&'static str>,
    footprint: Option<&'static str>,
    reproducibility: Reproducibility,
    fresh_occurrence: bool,
    question: Option<TypeId>,
    publishes: Option<FieldId>,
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
            self.subject.is_none() && matches!(self.evaluation, Evaluation::Fresh),
            "a question needs `evaluation = fresh` and no subject: a settled producer is read, never asked"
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
    pub const fn reads(self, reads: &'static [Read]) -> Self {
        Self { reads, ..self }
    }

    /// Adds one entity or relation whose complete set this producer owns.
    pub const fn emits<E: crate::__Emission<Allowed = crate::Openness<true>>>(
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

    pub const fn targets(self, targets: &'static [crate::EntityDecl]) -> Self {
        Self { targets, ..self }
    }

    pub const fn target_set(&self) -> &'static [crate::EntityDecl] {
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
        assert!(
            matches!(self.evaluation, Evaluation::Fresh),
            "a memo footprint needs `evaluation = fresh`: only pure producers use the content-addressed cache"
        );
        Self {
            memo: Some(footprint),
            ..self
        }
    }

    pub const fn subject<S: crate::WorthSubject>(self) -> Self {
        Self {
            subject: Some(S::Input::ENTITY),
            group: S::GROUP.as_ref(),
            ..self
        }
    }

    pub const fn subject_entity(&self) -> Option<crate::EntityDecl> {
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
            self.is_required() && matches!(self.evaluation, Evaluation::Fresh),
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

    /// Classify observations by row name and whether their supplier needs
    /// a derived value. Names use the row writer directly. An earlier
    /// producer output has a separate edge from its subject's fields.
    pub fn earlier_reads(&self, emitted: impl Fn(&str) -> bool) -> impl Fn(&str, bool) -> bool {
        #[derive(Default)]
        struct RankInputs {
            field: bool,
            probe: bool,
            output: bool,
            current: bool,
            own: bool,
            emitted: bool,
        }
        let mut tables = std::collections::BTreeMap::<_, RankInputs>::new();
        self.visit_inputs(|input, _| match input {
            Read::Earlier(f) => tables.entry(f.row()).or_default().field = true,
            Read::ProbesEarlier(i) => tables.entry(i.on()).or_default().probe = true,
            Read::Field(f) | Read::Evaluates(f) => {
                tables.entry(f.row()).or_default().current = true
            }
            Read::Probes(i) => tables.entry(i.on()).or_default().current = true,
            Read::UsesEarlier(_, row) => tables.entry(row).or_default().output = true,
            Read::Uses(_, row) => tables.entry(row).or_default().current = true,
            // A name follows its row: a prefix beside earlier reads alone,
            // and the settled population otherwise.
            Read::Names(_)
            | Read::Outgoing(_)
            | Read::Incoming(_)
            | Read::Predecessor(_)
            | Read::Disputes(_)
            | Read::Linked(_)
            | Read::Reaches(_)
            | Read::Rank(..)
            | Read::Departing(_)
            | Read::Reduces(_)
            | Read::Asks(_)
            | Read::Folds(_)
            | Read::Includes(_) => {}
        });
        if self.rank.is_some() {
            for name in self.emitted() {
                tables.entry(name).or_default().own = true;
            }
        }
        for (name, reads) in &mut tables {
            reads.emitted = emitted(name);
        }
        move |row, derived_input| {
            tables.get(row).is_some_and(|reads| {
                crate::kernel::earlier_only(
                    reads.field,
                    reads.probe,
                    reads.output,
                    reads.current,
                    reads.own,
                    crate::kernel::ranked_supplier(reads.emitted, derived_input),
                )
            })
        }
    }

    /// Explicitly serialize this stage across ranks in its partition.
    pub const fn global_barrier(self, reason: &'static str) -> Self {
        assert!(
            self.rank.is_some() && self.footprint.is_none() && self.global.is_none(),
            "declare one ranked footprint"
        );
        assert!(
            !reason.trim_ascii().is_empty(),
            "global footprint requires a non-empty reason"
        );
        Self {
            global: Some(reason),
            ..self
        }
    }

    pub const fn global_reason(&self) -> Option<&'static str> {
        self.global
    }

    /// Project this root's stage from a strictly earlier required output.
    pub const fn footprint_from<S: WorthProducer>(self) -> Self {
        assert!(
            self.rank.is_some() && self.global.is_none() && self.footprint.is_none(),
            "declare one ranked footprint"
        );
        Self {
            footprint: Some(S::NAME),
            ..self
        }
    }

    pub const fn footprint_source(&self) -> Option<&'static str> {
        self.footprint
    }

    pub fn observes_departures(&self) -> bool {
        self.manifest()
            .iter()
            .any(|r| matches!(r, Read::Departing(_)))
    }
    pub fn earlier_outputs(&self) -> Vec<&'static str> {
        self.manifest()
            .into_iter()
            .filter_map(|r| {
                if let Read::UsesEarlier(p, _) = r {
                    Some(p)
                } else {
                    None
                }
            })
            .collect()
    }
    pub fn upstream(&self) -> Vec<&'static str> {
        self.manifest()
            .into_iter()
            .filter_map(|r| {
                if let Read::Uses(p, _) = r {
                    Some(p)
                } else {
                    None
                }
            })
            .collect()
    }

    /// The authored rank field and owner reference.
    pub const fn rank(&self) -> Option<(FieldId, FieldId)> {
        self.rank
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

    fn visit_inputs(&self, mut visit: impl FnMut(Read, bool)) {
        if let Some((rank, owner)) = self.rank {
            visit(Read::Rank(rank, owner), false);
        }
        Read::visit(self.reads, false, &mut visit);
    }

    pub(crate) fn sources(&self) -> Vec<(Read, bool)> {
        let mut sources = Vec::new();
        self.visit_inputs(|r, included| sources.push((r, included)));
        sources
    }

    pub fn manifest(&self) -> Vec<Read> {
        let mut inputs = Vec::new();
        self.visit_inputs(|r, _| inputs.push(r));
        inputs
    }

    /// Whether [`Self::read_set`] names `row`, decided at compile time.
    pub(crate) const fn reads_row(&self, row: &str) -> bool {
        if let Some(subject) = self.subject
            && crate::names::same_name(subject.name(), row)
        {
            return true;
        }
        Read::contains_row(self.reads, row)
    }

    pub fn read_set(&self) -> Vec<&'static str> {
        let mut rows = Vec::new();
        if let Some(subject) = self.subject {
            rows.push(subject.name());
        }
        self.visit_inputs(|input, _| input.add_rows(&mut rows));
        rows.sort_unstable();
        rows.dedup();
        rows
    }

    pub fn linked_inputs(&self) -> Vec<crate::LinkedInput> {
        self.manifest()
            .into_iter()
            .filter_map(|r| {
                if let Read::Linked(l) = r {
                    Some(*l)
                } else {
                    None
                }
            })
            .collect()
    }

    /// The questions this recipe may ask of others, by name.
    pub fn asked_inputs(&self) -> Vec<&'static str> {
        self.manifest()
            .into_iter()
            .filter_map(|r| {
                if let Read::Asks(name) = r {
                    Some(name)
                } else {
                    None
                }
            })
            .collect()
    }

    /// The relation folds this recipe may read as whole summaries, by name.
    pub fn fold_inputs(&self) -> Vec<&'static str> {
        self.manifest()
            .into_iter()
            .filter_map(|r| {
                if let Read::Folds(name) = r {
                    Some(name)
                } else {
                    None
                }
            })
            .collect()
    }

    /// The ordered folds this producer may read as whole summaries.
    pub fn reduction_inputs(&self) -> Vec<crate::ReductionDecl> {
        self.manifest()
            .into_iter()
            .filter_map(|r| {
                if let Read::Reduces(d) = r {
                    Some(*d)
                } else {
                    None
                }
            })
            .collect()
    }

    /// Shared by the derive's compile-time check and program assembly.
    #[doc(hidden)]
    pub const fn undeclared_memo_field(&self) -> Option<FieldId> {
        let Some(memo) = self.memo else {
            return None;
        };
        let mut fields = memo.fields();
        while let [field, rest @ ..] = fields {
            if !Read::contains_field(self.reads, *field) {
                return Some(*field);
            }
            fields = rest;
        }
        None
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
    type Refusal: crate::ProducerRefusal;
    /// The persisted name, which [`ProducerDecl::name`] repeats.
    const NAME: &'static str;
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
/// `#[worth(question = MyQuestion)]` beside `evaluation = fresh`.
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
