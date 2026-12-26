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
    expression: BoundExpression,
    operands: Vec<(String, usize)>,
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
            expression: BoundExpression::new(expression, schema.clone()),
            operands,
        })
    }

    fn evaluate(&self, values: &[&Value]) -> Result<bool, Error> {
        let result = self.expression.evaluate(
            self.operands
                .iter()
                .zip(values)
                .map(|((name, _), value)| (name.as_str(), BoundExpression::scalar(name, value))),
        )?;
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
    ) -> Result<AdmittedExpression, worth_expr::Error> {
        let profile = ExpressionProfile::interactive();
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
    pub(crate) fn scalar(name: &str, value: &Value) -> Result<ExpressionValue, Error> {
        ExpressionValue::from_value(value).map_err(|_| Error::FilterOperandKind {
            operand: name.to_owned(),
            kind: value.kind(),
        })
    }
    pub(crate) fn evaluate<'a>(
        &self,
        values: impl IntoIterator<Item = (&'a str, Result<ExpressionValue, Error>)>,
    ) -> Result<ExpressionValue, Error> {
        let mut inputs = ExpressionInputs::builder(&self.schema);
        for (name, value) in values {
            inputs = inputs.bind(name, value?).map_err(expression_error)?;
        }
        self.program
            .evaluate(&inputs.build(), &ExpressionProfile::interactive())
            .into_result()
            .map_err(expression_error)
    }
}
