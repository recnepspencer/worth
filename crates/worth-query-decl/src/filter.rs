//! Post-disclosure `where` filters written in the expression language,
//! lowered into `worth-authz`'s disclosed-row predicate seam.

use worth_authz::{Comparison as CompareOp, Error, RowFilter};
use worth_expr::{
    AdmittedExpression, BoundComparison, BoundLiteral, CompiledExpression, ExpressionInputs,
    ExpressionProfile, ExpressionSchema, ExpressionType, ExpressionValue, IntegerType,
    OperandBound,
};

use worth_value::{InlineBytes, Value};

/// A boolean expression over the disclosed fields of a row.
///
/// Each operand reads one field. It evaluates through [`RowFilter`], which
/// hands it only the plain disclosed values of those fields: a row whose
/// filter would read a withheld field or a sealed secret never matches, so
/// whether a row matches depends only on what the audience observes of it.
#[derive(Clone, Debug)]
pub struct ExpressionFilter {
    expression: BoundExpression,
    operands: Vec<(String, usize)>,
    bounds: Vec<(usize, CompareOp, Value)>,
}

impl ExpressionFilter {
    /// Binds every operand `expression` reads to a field through `fields`
    /// (operand name, field index). Refuses a non-boolean expression or an
    /// operand without a field.
    pub fn new(
        expression: &AdmittedExpression,
        schema: &ExpressionSchema,
        fields: &[(&str, usize)],
    ) -> Result<Self, Error> {
        if *expression.result_type() != ExpressionType::Bool {
            return Err(Error::FilterNotBoolean);
        }
        let operands = expression
            .slots()
            .map(|(operand, _)| {
                fields
                    .iter()
                    .find(|(name, _)| *name == operand)
                    .map(|&(_, field)| (operand.to_owned(), field))
                    .ok_or_else(|| Error::FilterOperandUnbound {
                        operand: operand.to_owned(),
                    })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let bounds = (expression.operand_bounds().iter())
            .filter_map(|bound| {
                let slots = expression.slots().zip(&operands);
                let ((_, ty), (_, field)) =
                    { slots }.find(|((operand, _), _)| *operand == bound.operand())?;
                let op = field_comparison(bound);
                Some((*field, op, field_literal(bound.literal(), ty)?))
            })
            .collect();
        Ok(Self {
            expression: BoundExpression::new(expression, schema.clone()),
            operands,
            bounds,
        })
    }

    /// The comparisons of one field with a constant that every row the
    /// filter admits satisfies: field index, comparison, and the constant
    /// as the field stores it.
    pub(crate) fn bounds(&self) -> &[(usize, CompareOp, Value)] {
        &self.bounds
    }

    fn evaluate(&self, values: &[&Value]) -> Result<bool, Error> {
        let operands = self.operands.iter().zip(values).map(|((name, _), value)| {
            let bound = BoundExpression::scalar(value).ok_or_else(|| Error::FilterOperandKind {
                operand: name.clone(),
                kind: value.kind(),
            });
            (name.as_str(), bound)
        });
        let result = self.expression.evaluate(operands, expression_error)?;
        result.as_bool().ok_or(Error::FilterNotBoolean)
    }
}

impl ExpressionFilter {
    /// Whether one stored row's slots, one per declared field, satisfy
    /// the expression; a row missing an operand's value does not.
    pub fn matches(&self, slots: &[Option<Value>]) -> Result<bool, crate::Error> {
        let mut values = Vec::with_capacity(self.operands.len());
        for &(_, field) in &self.operands {
            let Some(value) = slots.get(field).and_then(Option::as_ref) else {
                return Ok(false);
            };
            values.push(value);
        }
        self.evaluate(&values)
            .map_err(|error| crate::Error::invalid("expression", error.to_string()))
    }
}

impl From<ExpressionFilter> for RowFilter {
    /// The disclosed-row filter that reads the operands' fields and
    /// evaluates the expression over their values.
    fn from(filter: ExpressionFilter) -> Self {
        let reads: Vec<usize> = filter.operands.iter().map(|&(_, field)| field).collect();
        RowFilter::new(reads, move |values| filter.evaluate(values))
    }
}

fn field_comparison(bound: &OperandBound<'_>) -> CompareOp {
    match bound.comparison() {
        BoundComparison::Equal => CompareOp::Eq,
        BoundComparison::Less => CompareOp::Lt,
        BoundComparison::LessEqual => CompareOp::Le,
        BoundComparison::Greater => CompareOp::Gt,
        BoundComparison::GreaterEqual => CompareOp::Ge,
    }
}

/// `literal` as a field read as `ty` stores it; `None` when no such field
/// holds it.
fn field_literal(literal: &BoundLiteral, ty: &ExpressionType) -> Option<Value> {
    match (literal, ty) {
        (BoundLiteral::Bool(value), _) => Some(Value::Bool(*value)),
        (BoundLiteral::Integer(value), ExpressionType::Integer(IntegerType::UInt64)) => {
            u64::try_from(*value).ok().map(Value::UInt)
        }
        (BoundLiteral::Integer(value), _) => i64::try_from(*value).ok().map(Value::Int),
        (BoundLiteral::String(value), _) => Some(Value::text(&**value)),
        (BoundLiteral::Bytes(value), _) => InlineBytes::try_new(&**value).ok().map(Value::Bytes),
    }
}

fn expression_error(error: worth_expr::Error) -> Error {
    Error::Expression(error.to_string())
}

/// A compiled expression and the schema against which its operands bind.
#[derive(Clone, Debug)]
pub(crate) struct BoundExpression {
    program: CompiledExpression,
    schema: ExpressionSchema,
}
impl BoundExpression {
    pub(crate) fn admit(
        draft: &worth_expr::ExpressionDraft,
        schema: &ExpressionSchema,
        expected: Option<&ExpressionType>,
        profile: ExpressionProfile,
    ) -> Result<AdmittedExpression, worth_expr::Error> {
        let catalog = worth_expr::ExpressionFunctionCatalog::builder(schema, profile).build();
        match expected {
            Some(ty) => draft.admit_as(schema, &catalog, profile, ty),
            None => draft.admit(schema, &catalog, profile),
        }
    }
    pub(crate) fn new(expression: &AdmittedExpression, schema: ExpressionSchema) -> Self {
        Self {
            program: expression.compile(),
            schema,
        }
    }
    /// `None` for a kind the expression language does not read.
    pub(crate) fn scalar(value: &Value) -> Option<ExpressionValue> {
        ExpressionValue::from_value(value).ok()
    }
    pub(crate) fn evaluate<'a, E>(
        &self,
        values: impl IntoIterator<Item = (&'a str, Result<ExpressionValue, E>)>,
        failed: impl Fn(worth_expr::Error) -> E,
    ) -> Result<ExpressionValue, E> {
        let mut inputs = ExpressionInputs::builder(&self.schema);
        for (name, value) in values {
            inputs = inputs.bind(name, value?).map_err(&failed)?;
        }
        self.program
            .evaluate(&inputs.build(), self.program.profile())
            .into_result()
            .map_err(failed)
    }
}
