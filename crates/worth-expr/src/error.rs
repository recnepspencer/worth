//! The one refusal type every expression phase returns.

use std::fmt;

use crate::source_map::SourceSpan;

/// A finite resource an expression phase meters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Resource {
    SourceBytes,
    SyntaxNodes,
    SyntaxDepth,
    CallDepth,
    AdmissionWork,
    ExpandedInstructions,
    CanonicalBytes,
    SemanticWork,
    VisitedElements,
    InputBytes,
    OutputBytes,
    ScratchBytes,
    RetainedConsumptionBytes,
    BitWidth,
    CatalogEntries,
}

/// Where a refusal occurred.
///
/// Source spans are provenance, never meaning. A draft built without source
/// text reports the syntax node ordinal instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Occurrence {
    Source(SourceSpan),
    Node(u32),
}

/// Why parsing, admission, installation or evaluation refused.
///
/// Widths show how three variants divide one concern: a width no type can
/// have, such as `Bits<0>`, is `InvalidValue`; a valid width above the
/// profile ceiling is `ResourceExceeded`; an operation's bounds on valid
/// widths, such as a slice past the bus, are `Bounds`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Error {
    /// Source text is not in the grammar.
    Syntax {
        reason: String,
        at: Option<Occurrence>,
    },
    /// A construct the language deliberately does not support.
    UnsupportedFeature {
        feature: &'static str,
        at: Option<Occurrence>,
    },
    /// A name resolves to no operand, local, type, field or function.
    UnknownBinding {
        name: String,
        at: Option<Occurrence>,
    },
    /// A name is declared twice or resolves more than one way.
    AmbiguousBinding {
        name: String,
        at: Option<Occurrence>,
    },
    /// An operand, argument or result has the wrong type.
    TypeMismatch {
        expected: String,
        found: String,
        at: Option<Occurrence>,
    },
    /// A context needs a type annotation, such as an empty list literal.
    TypeRequired {
        context: &'static str,
        at: Option<Occurrence>,
    },
    /// A literal, operand value or declaration is not well formed.
    InvalidValue {
        reason: &'static str,
        at: Option<Occurrence>,
    },
    /// Evaluation read an operand the inputs did not bind.
    MissingOperand {
        name: String,
        at: Option<Occurrence>,
    },
    /// Evaluation unwrapped an absent option.
    AbsentValue {
        at: Option<Occurrence>,
    },
    /// An index, slice or width outside its valid range.
    Bounds {
        reason: &'static str,
        at: Option<Occurrence>,
    },
    /// A checked operation left its type's range.
    ArithmeticOverflow {
        operation: &'static str,
        at: Option<Occurrence>,
    },
    /// An operation is undefined for its arguments, such as `sqrt(-1.0)`.
    ArithmeticDomain {
        reason: &'static str,
        at: Option<Occurrence>,
    },
    DivisionByZero {
        at: Option<Occurrence>,
    },
    /// An installed function's signature or body breaks its contract.
    FunctionContractMismatch {
        function: String,
        reason: &'static str,
        at: Option<Occurrence>,
    },
    /// A metered resource passed its profile ceiling.
    ResourceExceeded {
        resource: Resource,
        limit: u64,
        at: Option<Occurrence>,
    },
    /// A fact the crate establishes by construction did not hold.
    Invariant {
        reason: &'static str,
        at: Option<Occurrence>,
    },
}

/// What the syntax layer rejected; rendered into [`Error::Syntax`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SyntaxDenial {
    UnexpectedCharacter(char),
    UnexpectedToken { expected: &'static str },
    UnexpectedEnd { expected: &'static str },
    UnterminatedString,
    InvalidEscape,
    InvalidUnicodeScalar(u32),
    MalformedNumber,
    ChainedComparison,
    ChainedEquality,
    TrailingInput,
    InvalidIdentifier,
}

impl fmt::Display for SyntaxDenial {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnexpectedCharacter(found) => write!(f, "unexpected character {found:?}"),
            Self::UnexpectedToken { expected } => write!(f, "expected {expected}"),
            Self::UnexpectedEnd { expected } => write!(f, "input ended; expected {expected}"),
            Self::UnterminatedString => f.write_str("unterminated string literal"),
            Self::InvalidEscape => f.write_str("invalid escape sequence"),
            Self::InvalidUnicodeScalar(code) => write!(f, "U+{code:X} is not a Unicode scalar"),
            Self::MalformedNumber => f.write_str("malformed number literal"),
            Self::ChainedComparison => {
                f.write_str("chained comparison; combine comparisons with &&")
            }
            Self::ChainedEquality => f.write_str("chained equality; combine tests with &&"),
            Self::TrailingInput => f.write_str("input continues after a complete expression"),
            Self::InvalidIdentifier => f.write_str("not an identifier or qualified name"),
        }
    }
}

/// The construction vocabulary for [`Error`], before an occurrence is known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Detail {
    Syntax(SyntaxDenial),
    UnsupportedFeature(&'static str),
    UnknownBinding(String),
    AmbiguousBinding(String),
    TypeMismatch {
        expected: String,
        found: String,
    },
    TypeRequired(&'static str),
    InvalidValue(&'static str),
    MissingOperand(String),
    AbsentValue,
    Bounds(&'static str),
    ArithmeticOverflow(&'static str),
    ArithmeticDomain(&'static str),
    DivisionByZero,
    FunctionContractMismatch {
        function: String,
        reason: &'static str,
    },
    Invariant(&'static str),
}

impl Error {
    pub(crate) fn new(detail: Detail) -> Self {
        let at = None;
        match detail {
            Detail::Syntax(denial) => Self::Syntax {
                reason: denial.to_string(),
                at,
            },
            Detail::UnsupportedFeature(feature) => Self::UnsupportedFeature { feature, at },
            Detail::UnknownBinding(name) => Self::UnknownBinding { name, at },
            Detail::AmbiguousBinding(name) => Self::AmbiguousBinding { name, at },
            Detail::TypeMismatch { expected, found } => Self::TypeMismatch {
                expected,
                found,
                at,
            },
            Detail::TypeRequired(context) => Self::TypeRequired { context, at },
            Detail::InvalidValue(reason) => Self::InvalidValue { reason, at },
            Detail::MissingOperand(name) => Self::MissingOperand { name, at },
            Detail::AbsentValue => Self::AbsentValue { at },
            Detail::Bounds(reason) => Self::Bounds { reason, at },
            Detail::ArithmeticOverflow(operation) => Self::ArithmeticOverflow { operation, at },
            Detail::ArithmeticDomain(reason) => Self::ArithmeticDomain { reason, at },
            Detail::DivisionByZero => Self::DivisionByZero { at },
            Detail::FunctionContractMismatch { function, reason } => {
                Self::FunctionContractMismatch {
                    function,
                    reason,
                    at,
                }
            }
            Detail::Invariant(reason) => Self::Invariant { reason, at },
        }
    }

    /// A broken by-construction fact; `reason` names the fact.
    pub(crate) fn invariant(reason: &'static str) -> Self {
        Self::new(Detail::Invariant(reason))
    }

    pub(crate) fn at(detail: Detail, occurrence: Occurrence) -> Self {
        Self::new(detail).with_occurrence(occurrence)
    }

    pub(crate) fn resource(resource: Resource, limit: u64) -> Self {
        Self::ResourceExceeded {
            resource,
            limit,
            at: None,
        }
    }

    /// Records `occurrence` unless a more specific one is already known.
    pub(crate) fn with_occurrence(mut self, occurrence: Occurrence) -> Self {
        let at = self.at_mut();
        if at.is_none() {
            *at = Some(occurrence);
        }
        self
    }

    /// Where the refusal occurred, when known.
    pub fn occurrence(&self) -> Option<Occurrence> {
        match self {
            Self::Syntax { at, .. }
            | Self::UnsupportedFeature { at, .. }
            | Self::UnknownBinding { at, .. }
            | Self::AmbiguousBinding { at, .. }
            | Self::TypeMismatch { at, .. }
            | Self::TypeRequired { at, .. }
            | Self::InvalidValue { at, .. }
            | Self::MissingOperand { at, .. }
            | Self::AbsentValue { at }
            | Self::Bounds { at, .. }
            | Self::ArithmeticOverflow { at, .. }
            | Self::ArithmeticDomain { at, .. }
            | Self::DivisionByZero { at }
            | Self::FunctionContractMismatch { at, .. }
            | Self::ResourceExceeded { at, .. }
            | Self::Invariant { at, .. } => *at,
        }
    }

    /// The authored source span, when the draft came from source text.
    pub fn span(&self) -> Option<SourceSpan> {
        match self.occurrence() {
            Some(Occurrence::Source(span)) => Some(span),
            _ => None,
        }
    }

    fn at_mut(&mut self) -> &mut Option<Occurrence> {
        match self {
            Self::Syntax { at, .. }
            | Self::UnsupportedFeature { at, .. }
            | Self::UnknownBinding { at, .. }
            | Self::AmbiguousBinding { at, .. }
            | Self::TypeMismatch { at, .. }
            | Self::TypeRequired { at, .. }
            | Self::InvalidValue { at, .. }
            | Self::MissingOperand { at, .. }
            | Self::AbsentValue { at }
            | Self::Bounds { at, .. }
            | Self::ArithmeticOverflow { at, .. }
            | Self::ArithmeticDomain { at, .. }
            | Self::DivisionByZero { at }
            | Self::FunctionContractMismatch { at, .. }
            | Self::ResourceExceeded { at, .. }
            | Self::Invariant { at, .. } => at,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Syntax { reason, .. } => write!(f, "syntax error: {reason}"),
            Self::UnsupportedFeature { feature, .. } => write!(f, "unsupported: {feature}"),
            Self::UnknownBinding { name, .. } => write!(
                f,
                "`{name}` is not declared; declare it in the schema or function catalog"
            ),
            Self::AmbiguousBinding { name, .. } => {
                write!(f, "`{name}` is declared more than once; rename one")
            }
            Self::TypeMismatch {
                expected, found, ..
            } => write!(f, "expected {expected}, found {found}"),
            Self::TypeRequired { context, .. } => {
                write!(f, "{context} needs a type; annotate it")
            }
            Self::InvalidValue { reason, .. } => write!(f, "invalid value: {reason}"),
            Self::MissingOperand { name, .. } => {
                write!(f, "operand `{name}` is unbound; bind it in the inputs")
            }
            Self::AbsentValue { .. } => {
                f.write_str("an absent option was unwrapped; test it or use ??")
            }
            Self::Bounds { reason, .. } => write!(f, "out of bounds: {reason}"),
            Self::ArithmeticOverflow { operation, .. } => {
                write!(f, "{operation} overflowed its type; widen the operand type")
            }
            Self::ArithmeticDomain { reason, .. } => write!(f, "outside the domain: {reason}"),
            Self::DivisionByZero { .. } => f.write_str("division by zero; guard the divisor"),
            Self::FunctionContractMismatch {
                function, reason, ..
            } => write!(f, "function `{function}` breaks its contract: {reason}"),
            Self::ResourceExceeded {
                resource, limit, ..
            } => write!(
                f,
                "{resource:?} exceeded its ceiling of {limit}; simplify the expression or use a wider profile"
            ),
            Self::Invariant { reason, .. } => write!(f, "internal invariant broken: {reason}"),
        }
    }
}

impl std::error::Error for Error {}

pub(crate) type ExpressionResult<T> = Result<T, Error>;
