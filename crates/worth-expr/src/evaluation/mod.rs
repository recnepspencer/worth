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
use meter::{EvaluationMeter, COST_CONTRACT};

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
        ExpressionEvaluation {
            result,
            consumption,
            cost: machine.runtime.meter.cost(),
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
            match schema.operand(name) {
                Some(declared) if declared != ty => {
                    return Err(Error::new(Detail::TypeMismatch {
                        expected: ty.to_string(),
                        found: declared.to_string(),
                    }));
                }
                _ => operands.push(inputs.value(name).cloned()),
            }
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

    /// The versioned cost contract `cost` was charged under.
    pub fn cost_contract(&self) -> &'static str {
        COST_CONTRACT
    }

    pub fn identity(&self) -> &ExpressionProgramIdentity {
        &self.identity
    }
}
