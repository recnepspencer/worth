//! Pure, budgeted evaluation of admitted expressions.
//!
//! An admitted expression compiles once into an immutable plan. Each
//! evaluation binds a sealed input snapshot, runs to completion under the
//! effective work and memory ceilings, and ends with a value or a typed
//! denial, the reads it consumed, and its cost.

mod apply;
mod builtins;
mod buses;
mod compare;
mod compile;
mod comprehension;
mod conversion;
mod cost;
mod decimal;
mod digital;
mod float;
mod folds;
mod inputs;
mod integer;
mod invariant;
mod lazy;
mod machine;
mod maps;
mod meter;
mod narrowing;
mod numbers;
mod pair;
mod paths;
mod quantity;
mod scan;
mod text;
mod value;

use std::sync::Arc;

use super::admitted::AdmittedExpression;
use super::error::{Detail, Error, ExpressionResult};
use super::identity::ExpressionProgramIdentity;
use super::profile::ExpressionProfile;
use super::types::ExpressionType;

use compile::Compiled;
use machine::Machine;
use meter::EvaluationMeter;

pub use inputs::{ExpressionInputs, ExpressionInputsBuilder};
pub use meter::ExpressionCost;
pub use paths::{ExpressionConsumption, ExpressionPathStep, ExpressionRead, ExpressionReadKind};
pub use value::ExpressionValue;

/// An admitted expression lowered for evaluation. Cheap to clone and share.
#[derive(Debug, Clone)]
pub struct CompiledExpression(Arc<Compiled>);

impl AdmittedExpression {
    /// Lowers this expression and its function closure for evaluation.
    pub fn compile(&self) -> CompiledExpression {
        CompiledExpression(Arc::new(compile::compile(self)))
    }
}

impl CompiledExpression {
    /// The admission profile, before any per-evaluation narrowing.
    pub fn profile(&self) -> &ExpressionProfile {
        &self.0.profile
    }

    pub fn identity(&self) -> &ExpressionProgramIdentity {
        &self.0.identity
    }

    pub fn result_type(&self) -> &ExpressionType {
        self.0.expression.program.result_type()
    }

    /// The operands the expression may read, in canonical name order.
    pub fn slots(&self) -> impl ExactSizeIterator<Item = (&str, &ExpressionType)> {
        self.0.slots.iter().map(|(name, ty)| (&**name, ty))
    }

    /// Evaluates to completion over `inputs`.
    ///
    /// The effective limits are the tighter of the admitted profile and
    /// `profile`. Inputs over other type declarations, or an operand whose
    /// declared type differs from its slot, deny before any work; an operand
    /// left unbound denies only if evaluation reads it.
    pub fn evaluate(
        &self,
        inputs: &ExpressionInputs,
        profile: &ExpressionProfile,
    ) -> ExpressionEvaluation {
        let pair = self.0.pair.as_ref().filter(|_| *profile == self.0.profile);
        if let Some(pair) = pair
            && let Some((consumption, cost)) = pair.evidence.get()
            && let Some(value) = pair.evaluate(&self.0, inputs)
        {
            return ExpressionEvaluation {
                result: Ok(value),
                consumption: consumption.clone(),
                cost: *cost,
                identity: self.0.identity,
            };
        }
        let mut machine = match self.bind(inputs, profile) {
            Ok(machine) => machine,
            Err(denial) => {
                return ExpressionEvaluation {
                    result: Err(denial),
                    consumption: ExpressionConsumption::default(),
                    cost: ExpressionCost::default(),
                    identity: self.0.identity,
                };
            }
        };
        let result = machine.run();
        let (result, consumption) = match machine.runtime.recorder.finish(&self.0.slots) {
            Ok(consumption) => (result, consumption),
            Err(denial) => (Err(denial), ExpressionConsumption::default()),
        };
        let cost = machine.runtime.meter.cost();
        if let Some(pair) = pair
            && result.is_ok()
        {
            pair.evidence.get_or_init(|| (consumption.clone(), cost));
        }
        ExpressionEvaluation {
            result,
            consumption,
            cost,
            identity: self.0.identity,
        }
    }

    /// A machine over `inputs` that has done no work yet.
    fn bind(
        &self,
        inputs: &ExpressionInputs,
        profile: &ExpressionProfile,
    ) -> ExpressionResult<Machine> {
        let compiled = &self.0;
        let schema = inputs.schema();
        if !compiled.declarations.same_declarations(schema) {
            return Err(Error::new(Detail::TypeMismatch {
                expected: "inputs over the admitted type declarations".to_string(),
                found: "inputs over other type declarations".to_string(),
            }));
        }
        let mut operands = Vec::with_capacity(compiled.slots.len());
        for (name, ty) in compiled.slots.iter() {
            operands.push(inputs.checked(name, ty)?.cloned());
        }
        let meter = EvaluationMeter::new(&compiled.profile.meet(profile));
        Machine::new(compiled.clone(), operands.into(), meter)
    }
}

/// A completed evaluation: its value or denial, the operand reads it
/// depended on, its cost, and the program it evaluated.
#[derive(Debug, Clone)]
pub struct ExpressionEvaluation {
    result: ExpressionResult<ExpressionValue>,
    consumption: ExpressionConsumption,
    cost: ExpressionCost,
    identity: ExpressionProgramIdentity,
}

impl ExpressionEvaluation {
    pub fn result(&self) -> Result<&ExpressionValue, &Error> {
        self.result.as_ref()
    }

    pub fn into_result(self) -> ExpressionResult<ExpressionValue> {
        self.result
    }

    /// Reads the outcome depended on. A denial depends on the reads made
    /// before it, so a denied evaluation reports them too.
    pub fn consumption(&self) -> &ExpressionConsumption {
        &self.consumption
    }

    pub fn cost(&self) -> &ExpressionCost {
        &self.cost
    }

    pub fn identity(&self) -> &ExpressionProgramIdentity {
        &self.identity
    }
}
