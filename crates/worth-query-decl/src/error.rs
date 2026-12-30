//! The one refusal type of `worth-query-decl`.

use std::fmt;

use worth_id::TableId;
use worth_value::ValueKind;

/// Why a declaration, a typed field read or a program assembly refused.
/// Every message names what failed and the change that fixes it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Error {
    /// A declared reduction failed a summary law.
    UnlawfulSummary {
        reduction: &'static str,
        law: &'static str,
    },
    /// A value failed its codec or schema check.
    Value(worth_value::Error),
    /// A declaration name is not a lowercase dotted identifier.
    InvalidName { name: String },
    /// Two declarations of one program share a name.
    DuplicateName { name: String },
    /// A declaration refers to something the program does not declare.
    Undeclared {
        by: String,
        missing: String,
        list: &'static str,
    },
    /// Two entity names hash to one table identity, or two relation names
    /// to one relationship kind.
    TableCollision { first: String, second: String },
    /// A declaration breaks one of the declaration laws.
    InvalidDeclaration { item: String, reason: String },
    /// A stored value has a different kind from the field reading it.
    FieldKind {
        field: String,
        expected: ValueKind,
        found: ValueKind,
    },
    /// A required field has no value.
    MissingField { field: String },
    /// A field the reader may not observe was read as a plain value.
    Withheld { field: &'static str },
    /// An identity from one table was offered as a reference to another.
    WrongTable {
        entity: &'static str,
        expected: TableId,
        found: TableId,
    },
    /// A query filter does not admit as a boolean expression over the
    /// queried entity's fields.
    Filter { query: String, reason: String },
    /// No open ordered index can serve every call of this query.
    QueryRequiresIndex { query: &'static str },
    /// A declared invariant refused a candidate.
    RuleViolated { rule: &'static str, message: String },
    /// The host refused a charge or read of a rule, gate or invariant while
    /// it decided. The home answers with the storage fault or execution stop
    /// itself, so this never reaches a writer as a violation.
    Interrupted { item: &'static str },
    /// A host-bound rule has no closure on its home, is bound twice, or is
    /// bound by a closure made for another declaration.
    RuleBinding {
        rule: &'static str,
        reason: &'static str,
    },
}

impl Error {
    pub(crate) fn invalid(item: impl Into<String>, reason: impl Into<String>) -> Self {
        Self::InvalidDeclaration {
            item: item.into(),
            reason: reason.into(),
        }
    }
}

impl Error {
    /// Names the field of a kind mismatch raised before the field was known.
    pub(crate) fn for_field(self, name: &str) -> Self {
        let mut named = self;
        if let Self::FieldKind { field, .. } = &mut named
            && field.is_empty()
        {
            name.clone_into(field);
        }
        named
    }
}

impl From<worth_value::Error> for Error {
    fn from(error: worth_value::Error) -> Self {
        Self::Value(error)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnlawfulSummary { reduction, law } => write!(f, "summary `{reduction}` violates {law}"),
            Self::Value(error) => error.fmt(f),
            Self::InvalidName { name } => write!(
                f,
                "`{name}` is not a declaration name; use lowercase dotted identifiers such as `acme.account`"
            ),
            Self::DuplicateName { name } => write!(
                f,
                "`{name}` is declared twice in one program; give each declaration a distinct name"
            ),
            Self::Undeclared { by, missing, list } => write!(
                f,
                "`{by}` refers to `{missing}`, which the program does not declare; add it to `{list}: [...]` in `worth_program!`"
            ),
            Self::TableCollision { first, second } => write!(
                f,
                "`{first}` and `{second}` hash to the same identity (the table of an entity, an identified relation or a keyed record, or a relation's relationship kind); rename one of them"
            ),
            Self::InvalidDeclaration { item, reason } => write!(f, "`{item}`: {reason}"),
            Self::FieldKind {
                field,
                expected,
                found,
            } => write!(
                f,
                "field `{field}` holds a {found:?} value but is declared {expected:?}; read it with the type its schema declares"
            ),
            Self::MissingField { field } => write!(
                f,
                "required field `{field}` has no value; declare it `Option<T>` if it may be absent"
            ),
            Self::Withheld { field } => write!(
                f,
                "field `{field}` is not disclosed to this reader; read the row through its view, where a field that may be withheld is `Disclosed<T>` or `Sealed<T>`"
            ),
            Self::WrongTable {
                entity,
                expected,
                found,
            } => write!(
                f,
                "an identity from table {} is not a `{entity}` (table {}); reference rows of the declared entity only",
                found.get(),
                expected.get()
            ),
            Self::QueryRequiresIndex { query } => write!(f, "query `{query}` requires an ordered index with open keys and a required equality, membership, range or prefix parameter on its leading field, or a spatial index with an open box and one open partition fixed in every call"),
            Self::Filter { query, reason } => write!(
                f,
                "query `{query}` filter does not admit: {reason}; write a boolean expression over the queried entity's fields"
            ),
            Self::RuleViolated { rule, message } => write!(f, "rule `{rule}` refused: {message}"),
            Self::Interrupted { item } => write!(
                f,
                "`{item}` was interrupted before it decided; the home reports the storage fault or execution stop that ended it"
            ),
            Self::RuleBinding { rule, reason } => write!(f, "rule `{rule}` {reason}; bind each host-bound rule once with HomeBuilder::bind_changes or HomeBuilder::bind_invariant"),
        }
    }
}

impl std::error::Error for Error {}
