//! Expressions a program admits over its declared fields: a boolean over
//! one row's fields (a query filter or a gate's expression), and the
//! condition a manual field escalates under — a boolean over the field's
//! `base`, `ours` (target) and `theirs` (source) values, each typed as the
//! field's kind. Each is admitted once, when the program assembles; a
//! manual condition is evaluated by the spine on every merge that changes
//! the field, and a side where the value is absent, an operand of a kind
//! the expression language does not read, or any failure to evaluate
//! escalates.

use worth_expr::{ExpressionDraft, ExpressionProfile, ExpressionSchema, ExpressionType};
use worth_value::{Value, ValueKind};

use crate::filter::{BoundExpression, ExpressionFilter};
use crate::{Error, FieldDecl};

/// The three operands every manual condition reads.
const SIDES: [&str; 3] = ["base", "ours", "theirs"];

/// An admitted manual-field condition.
#[derive(Clone, Debug)]
pub struct ManualCondition {
    expression: BoundExpression,
}

impl ManualCondition {
    /// Admits `expression` over a field `field` of `kind`: a boolean over
    /// `base`, `ours` and `theirs`, refused when the expression language
    /// cannot read the kind or the expression does not admit.
    pub fn admit(field: &str, kind: ValueKind, expression: &str) -> Result<Self, Error> {
        let refuse = |reason: String| Error::invalid(field, reason);
        let ty = ExpressionType::from_value_kind(kind)
            .map_err(|_| refuse(format!("a manual condition cannot read a {kind:?} field")))?;
        let mut schema = ExpressionSchema::builder();
        for side in SIDES {
            schema = schema
                .operand(side, ty.clone())
                .map_err(|e| refuse(e.to_string()))?;
        }
        let schema = schema.build();
        let admitted = ExpressionDraft::parse(expression)
            .and_then(|draft| {
                BoundExpression::admit(&draft, &schema, None, ExpressionProfile::interactive())
            })
            .map_err(|e| refuse(e.to_string()))?;
        if *admitted.result_type() != ExpressionType::Bool {
            return Err(refuse("a manual condition is a boolean".to_owned()));
        }
        Ok(Self {
            expression: BoundExpression::new(&admitted, schema),
        })
    }

    /// Whether a source change of the field escalates, given its three
    /// values; anything short of the expression evaluating to `false`
    /// escalates.
    pub fn escalates(&self, sides: [Option<&Value>; 3]) -> bool {
        self.holds(sides) != Some(false)
    }

    fn holds(&self, sides: [Option<&Value>; 3]) -> Option<bool> {
        let [base, ours, theirs] = sides;
        self.expression
            .evaluate(
                SIDES
                    .into_iter()
                    .zip([base?, ours?, theirs?])
                    .map(|(name, value)| (name, BoundExpression::scalar(name, value))),
            )
            .ok()?
            .as_bool()
    }
}

/// Admits `source` as a boolean over `fields`, each operand a field the
/// language reads that holds no evolving type; refused with the reason.
pub(crate) fn admit_over(
    fields: &[FieldDecl],
    source: &str,
    profile: ExpressionProfile,
) -> Result<ExpressionFilter, String> {
    let mut schema = ExpressionSchema::builder();
    let mut bindings = Vec::new();
    for (index, field) in fields.iter().enumerate() {
        if let Some(ty) = ExpressionType::from_value_kind(field.shape().kind())
            .ok()
            .filter(|_| !field.identity().evolves())
        {
            schema = schema
                .operand(field.name(), ty)
                .map_err(|e| e.to_string())?;
            bindings.push((field.name(), index));
        }
    }
    let schema = schema.build();
    let admitted = ExpressionDraft::parse_within(source, &profile)
        .and_then(|draft| BoundExpression::admit(&draft, &schema, None, profile))
        .map_err(|e| e.to_string())?;
    ExpressionFilter::new(&admitted, &schema, &bindings).map_err(|e| e.to_string())
}
