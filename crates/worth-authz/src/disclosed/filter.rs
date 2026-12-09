//! Post-disclosure `where` filters written in the expression language.

use worth_expr::{
    AdmittedExpression, CompiledExpression, ExpressionInputs, ExpressionProfile, ExpressionSchema,
    ExpressionType, ExpressionValue,
};
use worth_value::Value;

use crate::disclosure::{DisclosedField, DisclosedRow};
use crate::Error;

/// A boolean expression over the disclosed fields of a row.
///
/// Each operand reads one field. The filter sees rows only after disclosure,
/// and a row whose filter would read a withheld or sealed field never
/// matches, so whether a row matches depends only on what the audience
/// observes of it.
#[derive(Clone, Debug)]
pub struct RowFilter {
    program: CompiledExpression,
    schema: ExpressionSchema,
    operands: Vec<(String, usize)>,
    profile: ExpressionProfile,
}

impl RowFilter {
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

    /// Whether `row` matches.
    pub fn matches(&self, row: &DisclosedRow) -> Result<bool, Error> {
        let mut inputs = ExpressionInputs::builder(&self.schema);
        for (operand, field) in &self.operands {
            let Some(DisclosedField::Value(value)) = row.field(*field) else {
                return Ok(false);
            };
            inputs = inputs
                .bind(operand, operand_value(operand, value)?)
                .map_err(Error::expression)?;
        }
        let result = self
            .program
            .evaluate(&inputs.build(), &self.profile)
            .into_result()
            .map_err(Error::expression)?;
        result.as_bool().ok_or(Error::FilterNotBoolean)
    }

    /// The rows of `rows` that match, in their order.
    pub fn retain(&self, rows: Vec<DisclosedRow>) -> Result<Vec<DisclosedRow>, Error> {
        let mut kept = Vec::with_capacity(rows.len());
        for row in rows {
            if self.matches(&row)? {
                kept.push(row);
            }
        }
        Ok(kept)
    }
}

/// The expression value of a stored value, for the kinds the expression
/// language reads.
fn operand_value(operand: &str, value: &Value) -> Result<ExpressionValue, Error> {
    let converted = match value {
        Value::Bool(value) => ExpressionValue::bool(*value),
        Value::Int(value) => ExpressionValue::integer(i128::from(*value)),
        Value::UInt(value) => ExpressionValue::integer(i128::from(*value)),
        Value::Float(value) => ExpressionValue::float64(*value).map_err(Error::expression)?,
        Value::Decimal(value) => ExpressionValue::decimal(*value),
        Value::Text(value) => ExpressionValue::string(value.as_str()),
        Value::Bytes(value) => ExpressionValue::bytes(value.as_bytes()),
        Value::Date(value) => ExpressionValue::date(*value),
        other => {
            return Err(Error::FilterOperandKind {
                operand: operand.to_owned(),
                kind: other.kind(),
            })
        }
    };
    Ok(converted)
}
