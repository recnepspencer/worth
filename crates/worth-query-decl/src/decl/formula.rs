//! Formulas over one row: a derived field's declared expression
//! (`#[worth(derived = "balance + credit_limit")]`) and a formula field's
//! stored source. Each reads the row's other required scalar fields by
//! name and, for a row disclosed with an owner, the owner's through the
//! field naming it (`principal * parent.rate`): the co-disclosure class
//! is all a formula may read, so its value, disclosed with the row, never
//! carries what another scope withholds. A formula is admitted against
//! exactly that scope, typed as its field, and disclosed no more widely
//! than the strictest field it reads; it is compiled to read exactly the
//! fields it names, owner fields included, so an edit of any other field
//! never re-evaluates it.

use worth_authz::FieldPolicy;
use worth_expr::{
    AdmittedExpression, ExpressionDraft, ExpressionSchema, ExpressionType, ExpressionTypeName,
    ExpressionValue,
};
use worth_value::{
    ColumnReader, ColumnWriter, Error as ValueError, TypeFingerprint, Value, ValueKind,
    WorthBinaryValue,
};

use super::EntityDecl;
use crate::filter::BoundExpression;
use crate::FieldDecl;

/// The record type the owner a row is disclosed with is read through.
const OWNER: &str = "Owner";

/// One field a formula reads.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum FormulaRead {
    /// Field `index` of the row itself; of a formula field, its value.
    Own(usize),
    /// Field `index` of the owner the row is disclosed with, reached
    /// through the row's field naming it.
    Owner(usize),
}

/// Why a formula does not admit, and the byte span of its source at fault
/// when one part of it is.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FormulaRefusal {
    span: Option<(u32, u32)>,
    reason: String,
    cause: FormulaCause,
}

impl FormulaRefusal {
    pub(super) fn whole(reason: impl Into<String>) -> Self {
        Self {
            span: None,
            reason: reason.into(),
            cause: FormulaCause::NotAdmitted,
        }
    }

    pub(super) fn cycle(reason: String) -> Self {
        Self {
            cause: FormulaCause::Cycle,
            ..Self::whole(reason)
        }
    }

    /// What a settlement that meets this refusal reports.
    pub fn cause(&self) -> FormulaCause {
        self.cause
    }

    /// The `[start, end)` byte span of the source at fault.
    pub fn span(&self) -> Option<(u32, u32)> {
        self.span
    }

    pub fn reason(&self) -> &str {
        &self.reason
    }
}

/// Why an admitted formula has no value over the cells it read.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FormulaCause {
    /// The stored source no longer admits over the row as merged.
    NotAdmitted,
    /// The stored source reads its own value through other formulas.
    Cycle,
    AbsentOperand,
    DivisionByZero,
    Overflow,
    OutsideDomain,
    OutOfBounds,
    ResourceExceeded,
    /// An operand or the result is not of the declared kind.
    WrongKind,
}

impl FormulaCause {
    const ALL: [Self; 9] = [
        Self::NotAdmitted,
        Self::Cycle,
        Self::AbsentOperand,
        Self::DivisionByZero,
        Self::Overflow,
        Self::OutsideDomain,
        Self::OutOfBounds,
        Self::ResourceExceeded,
        Self::WrongKind,
    ];

    const fn tag(self) -> u8 {
        match self {
            Self::NotAdmitted => 0,
            Self::Cycle => 1,
            Self::AbsentOperand => 2,
            Self::DivisionByZero => 3,
            Self::Overflow => 4,
            Self::OutsideDomain => 5,
            Self::OutOfBounds => 6,
            Self::ResourceExceeded => 7,
            Self::WrongKind => 8,
        }
    }
}

impl std::fmt::Display for FormulaCause {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NotAdmitted => "its formula no longer admits",
            Self::Cycle => "its formula reads its own value",
            Self::AbsentOperand => "an operand is absent",
            Self::DivisionByZero => "division by zero",
            Self::Overflow => "arithmetic overflow",
            Self::OutsideDomain => "an operation is undefined for its operands",
            Self::OutOfBounds => "an index or width is out of bounds",
            Self::ResourceExceeded => "evaluation exceeded a resource bound",
            Self::WrongKind => "a value is not of the declared kind",
        })
    }
}

impl WorthBinaryValue for FormulaCause {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("worth.formula_cause", 1);
    const MIN_WIRE_BYTES: usize = 1;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), ValueError> {
        out.write_tag_u8(self.tag());
        Ok(())
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, ValueError> {
        let tag = input.read_tag_u8()?;
        let cause = Self::ALL.into_iter().find(|cause| cause.tag() == tag);
        cause.ok_or(ValueError::UnknownTag { tag: tag.into() })
    }
}

impl From<worth_expr::Error> for FormulaCause {
    fn from(error: worth_expr::Error) -> Self {
        use worth_expr::Error as Expr;
        match error {
            Expr::MissingOperand { .. } | Expr::AbsentValue { .. } => Self::AbsentOperand,
            Expr::DivisionByZero { .. } => Self::DivisionByZero,
            Expr::ArithmeticOverflow { .. } => Self::Overflow,
            Expr::ArithmeticDomain { .. } => Self::OutsideDomain,
            Expr::Bounds { .. } => Self::OutOfBounds,
            Expr::ResourceExceeded { .. } => Self::ResourceExceeded,
            Expr::TypeMismatch { .. } | Expr::InvalidValue { .. } => Self::WrongKind,
            // Admission and compilation settle these before any evaluation.
            Expr::Syntax { .. }
            | Expr::UnsupportedFeature { .. }
            | Expr::UnknownBinding { .. }
            | Expr::AmbiguousBinding { .. }
            | Expr::TypeRequired { .. }
            | Expr::FunctionContractMismatch { .. }
            | Expr::Invariant { .. } => Self::NotAdmitted,
        }
    }
}

/// How one operand is bound from the values read: one value, or the
/// owner record's fields in order (indexes into the reads).
#[derive(Clone, Debug)]
enum Binding {
    Value(usize),
    Record(Vec<usize>),
}

/// An admitted formula: compiled, with exactly the fields it reads.
#[derive(Clone, Debug)]
pub struct Formula {
    expression: BoundExpression,
    slots: Vec<(Box<str>, Binding)>,
    reads: Vec<FormulaRead>,
    kind: ValueKind,
}

/// The owner side of a formula's scope: the row's field naming the owner,
/// the owner's fields, and those of them the record declares.
type OwnerScope<'a> = (&'static str, &'a [FieldDecl], &'a [usize]);

impl Formula {
    /// Admits `source` (a leading `=` aside) as the formula of field
    /// `field` of `entity`, among `entities`: typed as the field's kind,
    /// over the row's scope, not reading the field itself, and disclosed
    /// no more widely than what it reads.
    pub fn admit(
        entities: &[EntityDecl],
        entity: &EntityDecl,
        field: usize,
        source: &str,
    ) -> Result<Self, FormulaRefusal> {
        let fields = entity.field_decls();
        let target = (fields.get(field)).ok_or_else(|| FormulaRefusal::whole("no such field"))?;
        let kind = target.formula().unwrap_or(target.shape().kind());
        let expected = result_type(kind).ok_or_else(|| {
            FormulaRefusal::whole(format!(
                "a formula computes an integer, a decimal or a boolean, not a {kind:?}"
            ))
        })?;
        let body = source
            .trim_start()
            .strip_prefix('=')
            .unwrap_or(source.trim_start());
        let offset = u32::try_from(source.len() - body.len()).unwrap_or(0);
        let owner = match entity.disclosure_owner() {
            Some(class) => {
                let via = fields.get(class.via()).map(FieldDecl::name);
                let decl = entities.iter().find(|e| e.name() == class.owner());
                via.zip(decl.map(EntityDecl::field_decls))
            }
            None => None,
        };
        let draft =
            ExpressionDraft::parse(body).map_err(|e| FormulaRefusal::from(e).shifted(offset))?;
        let mut used = Vec::new();
        if let Some((via, owned)) = owner {
            let names = draft.projected_fields(via)?;
            used.extend(
                owned
                    .iter()
                    .enumerate()
                    .filter(|(_, field)| names.contains(field.name()) && readable(field).is_some())
                    .map(|(index, _)| index),
            );
        }
        let scope = owner.map(|(via, owned)| (via, owned, used.as_slice()));
        let (admitted, schema) =
            admit_in(fields, scope, &draft, &expected).map_err(|e| e.shifted(offset))?;
        if let Some((via, _)) = owner.filter(|(via, _)| uses(&admitted, via))
            && admitted
                .operand_fields(via)
                .is_none_or(|read| read.len() != used.len())
        {
            return Err(FormulaRefusal::whole(format!(
                "a formula reads the owner's fields one by one, never the owner whole ({via})"
            )));
        }
        if uses(&admitted, target.name()) {
            return Err(FormulaRefusal::cycle(format!(
                "a cycle: the formula of `{}` reads its own value",
                target.name()
            )));
        }
        let policies = (admitted.slots())
            .filter_map(|(name, _)| fields.iter().find(|f| f.name() == name))
            .chain(
                owner
                    .iter()
                    .flat_map(|(_, owned)| used.iter().filter_map(|i| owned.get(*i))),
            )
            .map(|field| field.shape().policy());
        let declared = target.shape().policy();
        match FieldPolicy::fed(policies) {
            Some(fed) if FieldPolicy::fed([fed, declared]) == Some(declared) => {}
            Some(_) => return Err(FormulaRefusal::whole(format!("field policy: `{}` is disclosed more widely than a field its formula reads; declare it as strictly", target.name()))),
            None => return Err(FormulaRefusal::whole("field policy: a secret field, or fields gated differently, never feed a formula")),
        }
        let (mut slots, mut reads) = (Vec::new(), Vec::new());
        for (name, _) in admitted.slots() {
            // The owner operand is named by the row's field naming the owner.
            let own = match owner.is_some_and(|(via, _)| via == name) {
                true => None,
                false => fields.iter().position(|f| f.name() == name),
            };
            let binding = match own {
                Some(index) => {
                    reads.push(FormulaRead::Own(index));
                    Binding::Value(reads.len() - 1)
                }
                None => Binding::Record(
                    (used.iter())
                        .map(|index| {
                            reads.push(FormulaRead::Owner(*index));
                            reads.len() - 1
                        })
                        .collect(),
                ),
            };
            slots.push((name.into(), binding));
        }
        Ok(Self {
            expression: BoundExpression::new(&admitted, schema),
            slots,
            reads,
            kind,
        })
    }

    /// The fields the formula reads, in the order [`Formula::evaluate`]
    /// takes their values.
    pub fn reads(&self) -> &[FormulaRead] {
        &self.reads
    }

    /// The fields of the row itself the formula reads.
    pub fn own_reads(&self) -> impl Iterator<Item = usize> + '_ {
        self.reads.iter().filter_map(|read| match read {
            FormulaRead::Own(index) => Some(*index),
            FormulaRead::Owner(_) => None,
        })
    }

    /// The formula's value over `values`, one per [`Formula::reads`]; an
    /// absent operand or a failed evaluation is the cause it has none.
    pub fn evaluate(&self, values: &[Option<Value>]) -> Result<Value, FormulaCause> {
        let operand = |at: &usize| {
            let value = values.get(*at).and_then(Option::as_ref);
            let value = value.ok_or(FormulaCause::AbsentOperand)?;
            BoundExpression::scalar(value).ok_or(FormulaCause::WrongKind)
        };
        let operands = self.slots.iter().map(|(name, binding)| {
            let value = match binding {
                Binding::Value(at) => operand(at),
                Binding::Record(ats) => (ats.iter().map(operand))
                    .collect::<Result<_, _>>()
                    .map(ExpressionValue::record),
            };
            (name.as_ref(), value)
        });
        let result = self.expression.evaluate(operands, FormulaCause::from)?;
        output(self.kind, &result).ok_or(FormulaCause::WrongKind)
    }
}

impl FormulaRefusal {
    fn shifted(self, offset: u32) -> Self {
        let span = self.span.map(|(start, end)| (start + offset, end + offset));
        Self { span, ..self }
    }
}

impl From<worth_expr::Error> for FormulaRefusal {
    fn from(error: worth_expr::Error) -> Self {
        Self {
            span: error.span().map(|span| (span.start(), span.end())),
            reason: error.to_string(),
            cause: FormulaCause::NotAdmitted,
        }
    }
}

fn uses(admitted: &AdmittedExpression, name: &str) -> bool {
    admitted.slots().any(|(slot, _)| slot == name)
}

/// The operand type of `field` when a formula may read it: a required
/// scalar the expression language reads, not holding an evolving type; a
/// formula field reads as its value.
fn readable(field: &FieldDecl) -> Option<ExpressionType> {
    let shape = field.shape();
    if shape.is_optional() || field.members().is_some() || field.identity().evolves() {
        return None;
    }
    ExpressionType::from_value_kind(field.formula().unwrap_or(shape.kind())).ok()
}

fn admit_in(
    fields: &[FieldDecl],
    owner: Option<OwnerScope<'_>>,
    source: &ExpressionDraft,
    expected: &ExpressionType,
) -> Result<(AdmittedExpression, ExpressionSchema), FormulaRefusal> {
    let schema = admitted_schema(fields, owner).map_err(FormulaRefusal::whole)?;
    let admitted = BoundExpression::admit(
        source,
        &schema,
        Some(expected),
        worth_expr::ExpressionProfile::interactive(),
    )?;
    Ok((admitted, schema))
}

/// Every readable field of the row as an operand, and the owner as one
/// record operand of the owner fields `owner` declares.
fn admitted_schema(
    fields: &[FieldDecl],
    owner: Option<OwnerScope<'_>>,
) -> Result<ExpressionSchema, String> {
    let mut schema = ExpressionSchema::builder();
    if let Some((via, owned, declared)) = owner {
        let record = (declared.iter())
            .filter_map(|index| owned.get(*index))
            .filter_map(|field| readable(field).map(|ty| (field.name(), ty)));
        let name = ExpressionTypeName::new(OWNER, 1).map_err(|e| e.to_string())?;
        schema = (schema.record(OWNER, 1, record))
            .and_then(|schema| schema.operand(via, ExpressionType::Record(name)))
            .map_err(|e| e.to_string())?;
    }
    for field in fields {
        if let Some(ty) = readable(field) {
            schema = schema
                .operand(field.name(), ty)
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(schema.build())
}

/// The expression type a formula of `kind` computes: an integer, a
/// decimal or a boolean.
fn result_type(kind: ValueKind) -> Option<ExpressionType> {
    let computed = matches!(
        kind,
        ValueKind::Int | ValueKind::UInt | ValueKind::Decimal | ValueKind::Bool
    );
    computed
        .then(|| ExpressionType::from_value_kind(kind).ok())
        .flatten()
}

/// `result` as a stored value of `kind`; `None` for a kind no formula
/// computes, or a result not of it.
fn output(kind: ValueKind, result: &ExpressionValue) -> Option<Value> {
    match kind {
        ValueKind::Int => result
            .as_integer()
            .and_then(|v| i64::try_from(v).ok())
            .map(Value::Int),
        ValueKind::UInt => result
            .as_integer()
            .and_then(|v| u64::try_from(v).ok())
            .map(Value::UInt),
        ValueKind::Decimal => result.as_decimal().map(Value::decimal),
        ValueKind::Bool => result.as_bool().map(Value::Bool),
        ValueKind::Float
        | ValueKind::BigInt
        | ValueKind::Text
        | ValueKind::Bytes
        | ValueKind::Date
        | ValueKind::Timestamp
        | ValueKind::Entity
        | ValueKind::Name
        | ValueKind::Blob
        | ValueKind::Secret
        | ValueKind::Stamp => None,
    }
}
