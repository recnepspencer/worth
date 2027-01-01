//! Userland-safe refusal categories, structured diagnostics, and typed payloads.

use std::fmt;

use worth_authz::GateId;
use worth_exec::ExecutionStop;
use worth_id::EntityId;
use worth_query_decl::lowering::{ProducerRefusal, RefusalOf, WorthAnswer, WorthProducer};
use worth_value::{decode_admitted, encode_column, DecodeBudget};

use super::Error;

/// Closed userland refusal category.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum ErrorKind {
    NotFound,
    Unauthorized,
    Conflict,
    Invalid,
    Invariant,
    Formula,
    Gate,
    ProducerRefusal,
    AnswerRefusal,
    BudgetExceeded,
    Cancelled,
    StepUpRequired,
    Unavailable,
    Internal,
}

/// Stable machine-readable refusal metadata, including S8 oracle posture.
pub type RefusalSpec = worth_id::ErrorSpec;

/// Why an operation was interrupted before producing an answer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Interruption {
    Cancelled,
    TimedOut,
    BudgetExceeded,
    NestedBudgetExceeded,
    WorkerPanicked,
    Storage,
}

impl Interruption {
    pub(crate) const fn from_execution_stop(stop: ExecutionStop) -> Self {
        match stop {
            ExecutionStop::BudgetExceeded => Self::BudgetExceeded,
            ExecutionStop::NestedBudgetExceeded => Self::NestedBudgetExceeded,
            ExecutionStop::Cancelled => Self::Cancelled,
            ExecutionStop::TimedOut => Self::TimedOut,
            ExecutionStop::WorkerPanicked => Self::WorkerPanicked,
        }
    }

    pub(crate) const fn execution_stop(self) -> Option<ExecutionStop> {
        match self {
            Self::BudgetExceeded => Some(ExecutionStop::BudgetExceeded),
            Self::NestedBudgetExceeded => Some(ExecutionStop::NestedBudgetExceeded),
            Self::Cancelled => Some(ExecutionStop::Cancelled),
            Self::TimedOut => Some(ExecutionStop::TimedOut),
            Self::WorkerPanicked => Some(ExecutionStop::WorkerPanicked),
            Self::Storage => None,
        }
    }
}

/// A declared invariant violation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Violation {
    rule: &'static str,
    message: Box<str>,
}

impl Violation {
    pub(crate) fn new(rule: &'static str, message: Box<str>) -> Self {
        Self { rule, message }
    }

    pub fn rule(&self) -> &'static str {
        self.rule
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}

/// A formula admission fault with an optional source byte span.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FormulaFault {
    entity: &'static str,
    field: &'static str,
    span: Option<(u32, u32)>,
    reason: Box<str>,
}

impl FormulaFault {
    pub(crate) fn new(
        entity: &'static str,
        field: &'static str,
        span: Option<(u32, u32)>,
        reason: Box<str>,
    ) -> Self {
        Self {
            entity,
            field,
            span,
            reason,
        }
    }

    pub fn entity(&self) -> &'static str {
        self.entity
    }

    pub fn field(&self) -> &'static str {
        self.field
    }

    pub fn span(&self) -> Option<(u32, u32)> {
        self.span
    }

    pub fn reason(&self) -> &str {
        &self.reason
    }
}

/// A branch policy gate refusal.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GateRefusal {
    gate: GateId,
    reason: Option<&'static str>,
    subject: Option<EntityId>,
}

impl GateRefusal {
    pub(crate) const fn new(
        gate: GateId,
        reason: Option<&'static str>,
        subject: Option<EntityId>,
    ) -> Self {
        Self {
            gate,
            reason,
            subject,
        }
    }

    pub fn gate(&self) -> GateId {
        self.gate
    }

    pub fn reason(&self) -> Option<&'static str> {
        self.reason
    }

    pub fn subject(&self) -> Option<EntityId> {
        self.subject
    }
}

/// Why a cursor handed back to the home was refused.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CursorRefusal {
    /// The bytes are not a cursor this home's encoding produces.
    Malformed,
    /// The authentication tag does not match: the cursor was forged or
    /// altered after it was issued.
    Forged,
    /// The cursor was issued for another home, branch, query, parameters,
    /// filter or order.
    Foreign,
}

/// Why a keyed run's outcome cannot be told.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IdempotencyUnknownReason {
    /// The key was issued before the retention watermark, and no receipt
    /// answers it: a retired one may have.
    RetentionExpired,
}

/// An emitted table's immediate owner differs from the producer's root.
#[derive(Clone, Debug, Eq, PartialEq)]
// v2-guard: plain-data
pub struct EmissionOwner {
    pub producer: &'static str,
    pub table: &'static str,
    pub root: &'static str,
    pub required: &'static str,
}

/// The refusal that stopped a commit, under the producer that made it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RefusedProducer(worth_relational::RefusedProducer);

impl RefusedProducer {
    pub(crate) fn new(refused: worth_relational::RefusedProducer) -> Self {
        Self(refused)
    }

    pub(super) fn shown(&self) -> Option<&str> {
        self.0.shown.as_deref()
    }

    pub fn producer(&self) -> &'static str {
        self.0.label.producer
    }

    pub fn subject(&self) -> EntityId {
        self.0.subject
    }

    /// The evidence, if `W` at its declared version refused.
    pub fn of<W: WorthProducer>(&self) -> Option<Result<W::Refusal, Error>> {
        let same =
            W::PRODUCER.name() == self.0.label.producer && W::PRODUCER.version() == self.0.version;
        same.then(|| self.0.refusal.decode().map_err(Error::from))
    }
}

/// A value its question's check refused, with the declared reason.
#[derive(Clone, Debug)]
pub struct AnswerRefusal {
    answer: &'static str,
    reason: Vec<u8>,
    shown: Box<str>,
}

impl AnswerRefusal {
    pub fn new(
        answer: &'static str,
        reason: &impl ProducerRefusal,
    ) -> Result<Self, worth_value::Error> {
        Ok(Self {
            answer,
            reason: encode_column(reason)?.into_vec(),
            shown: reason.to_string().into(),
        })
    }

    /// The answer entity whose check refused.
    pub(super) fn shown(&self) -> &str {
        &self.shown
    }

    pub fn answer(&self) -> &'static str {
        self.answer
    }

    /// The canonical bytes of the typed reason.
    pub fn as_bytes(&self) -> &[u8] {
        &self.reason
    }

    /// The typed reason, when `A` is the answer that was refused.
    pub fn reason<A: WorthAnswer>(&self) -> Option<RefusalOf<A>> {
        (self.answer == A::ROW_NAME)
            .then(|| decode_admitted(&self.reason, DecodeBudget::STORED).ok())
            .flatten()
    }
}

impl fmt::Display for AnswerRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "the value for `{}` was refused: {}",
            self.answer, self.shown
        )
    }
}

/// What prevented the declared recipe from being installed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RecipeBinding {
    Missing,
    Duplicate,
    DeclarationMismatch,
}
impl RecipeBinding {
    pub(super) fn fix(self) -> &'static str {
        match self {
            Self::Missing=>"Bind the question with HomeBuilder::bind_recipe before opening.",
            Self::Duplicate=>"Remove the second binding. A question declared with #[question] installs its recipe automatically.",
            Self::DeclarationMismatch=>"Use the same question declaration in the program and in HomeBuilder::bind_recipe."
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WriteReason {
    Undeclared,
    Guarded,
    InitialMismatch,
    Derived,
}

/// Declared names only. The rejected input is never retained.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WriteViolation {
    pub action: &'static str,
    pub entity: &'static str,
    pub field: Option<&'static str>,
    pub verb: worth_query_decl::lowering::EditVerb,
    pub reason: WriteReason,
}
impl WriteReason {
    pub(super) fn fix(self) -> &'static str {
        match self {
            Self::Undeclared => "Add this target to writes(...) on the action.",
            Self::Guarded => "Use an action listed in written_by(...).",
            Self::InitialMismatch => {
                "Omit the field at creation or supply its declared initial value."
            }
            Self::Derived => "Change the formula inputs and let settlement compute this field.",
        }
    }
}
impl std::fmt::Display for WriteViolation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        use worth_query_decl::lowering::EditVerb;
        let verb = match self.verb {
            EditVerb::Insert => "insert",
            EditVerb::Set => "set",
            EditVerb::Delete => "delete",
            EditVerb::Link => "link",
            EditVerb::Unlink => "unlink",
            EditVerb::Other => "change",
        };
        write!(f, "action `{}` cannot {verb} `{}", self.action, self.entity)?;
        if let Some(field) = self.field {
            write!(f, ".{field}")?;
        }
        write!(f, "`. {}", self.reason.fix())
    }
}
