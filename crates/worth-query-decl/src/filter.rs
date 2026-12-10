//! Post-disclosure `where` filters written in the expression language,
//! lowered into `worth-authz`'s disclosed-row predicate seam.

use worth_authz::{Error, RowFilter};
use worth_expr::{
    AdmittedExpression, CompiledExpression, ExpressionInputs, ExpressionProfile, ExpressionSchema,
    ExpressionType, ExpressionValue,
};
use worth_value::Value;

/// A boolean expression over the disclosed fields of a row.
///
/// Each operand reads one field. It evaluates through [`RowFilter`], which
/// hands it only the plain disclosed values of those fields: a row whose
/// filter would read a withheld field or a sealed secret never matches, so
/// whether a row matches depends only on what the audience observes of it.
#[derive(Clone, Debug)]
pub struct ExpressionFilter {
    program: CompiledExpression,
    schema: ExpressionSchema,
    operands: Vec<(String, usize)>,
    profile: ExpressionProfile,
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
            .collect::<Result<_, _>>()?;
        Ok(Self {
            program: expression.compile(),
            schema: schema.clone(),
            operands,
            profile: ExpressionProfile::interactive(),
        })
    }

    /// Evaluates under `profile`'s limits instead of the interactive ones.
    #[must_use]
    pub fn with_profile(mut self, profile: ExpressionProfile) -> Self {
        self.profile = profile;
        self
    }

    /// Whether the operands' values, in binding order, satisfy the
    /// expression.
    fn evaluate(&self, values: &[&Value]) -> Result<bool, Error> {
        let mut inputs = ExpressionInputs::builder(&self.schema);
        for ((operand, _), value) in self.operands.iter().zip(values) {
            inputs = inputs
                .bind(operand, operand_value(operand, value)?)
                .map_err(expression_error)?;
        }
        let result = self
            .program
            .evaluate(&inputs.build(), &self.profile)
            .into_result()
            .map_err(expression_error)?;
        result.as_bool().ok_or(Error::FilterNotBoolean)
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

fn expression_error(error: worth_expr::Error) -> Error {
    Error::Expression(error.to_string())
}

/// The expression value of a stored value, for the kinds the expression
/// language reads.
fn operand_value(operand: &str, value: &Value) -> Result<ExpressionValue, Error> {
    let converted = match value {
        Value::Bool(value) => ExpressionValue::bool(*value),
        Value::Int(value) => ExpressionValue::integer(i128::from(*value)),
        Value::UInt(value) => ExpressionValue::integer(i128::from(*value)),
        Value::Float(value) => ExpressionValue::float64(*value).map_err(expression_error)?,
        Value::Decimal(value) => ExpressionValue::decimal(*value),
        Value::Text(value) => ExpressionValue::string(value.as_str()),
        Value::Bytes(value) => ExpressionValue::bytes(value.as_bytes()),
        Value::Date(value) => ExpressionValue::date(*value),
        other @ (Value::BigInt(_)
        | Value::Timestamp(_)
        | Value::Entity(_)
        | Value::Name(_)
        | Value::Blob(_)
        | Value::Secret(_)
        | Value::Stamp(_)) => {
            return Err(Error::FilterOperandKind {
                operand: operand.to_owned(),
                kind: other.kind(),
            })
        }
    };
    Ok(converted)
}
