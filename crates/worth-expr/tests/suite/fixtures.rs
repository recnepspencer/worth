//! A shared engineering schema, its inputs, and run helpers.

use worth_expr::{
    AdmittedExpression, BaseDimension, Error, ExpressionDimension, ExpressionDraft,
    ExpressionEvaluation, ExpressionFunctionCatalog, ExpressionFunctionDeclaration,
    ExpressionInputs, ExpressionProfile, ExpressionSchema, ExpressionStep, ExpressionType,
    ExpressionTypeName, ExpressionValue, IntegerType,
};
use worth_value::{CanonicalF64, CivilDate, Decimal};

pub fn length() -> ExpressionType {
    ExpressionType::Quantity(ExpressionDimension::base(BaseDimension::Length))
}

pub fn nominal(name: &str) -> ExpressionTypeName {
    ExpressionTypeName::new(name, 1).expect("fixture names are valid")
}

/// Engineering quantities, a nominal record and enum, options, collections,
/// decimals, dates and digital buses.
pub fn schema() -> ExpressionSchema {
    let build = || -> Result<ExpressionSchema, Error> {
        Ok(ExpressionSchema::builder()
            .enumeration("Material", 1, ["Steel", "Timber"])?
            .record(
                "Frame",
                1,
                [
                    ("thickness", length()),
                    ("material", ExpressionType::Enum(nominal("Material"))),
                ],
            )?
            .operand("width", ExpressionType::Float64)?
            .operand("depth", ExpressionType::Float64)?
            .operand("clear_width", length())?
            .operand("frame", ExpressionType::Record(nominal("Frame")))?
            .operand(
                "members",
                ExpressionType::list(ExpressionType::Record(nominal("Frame"))),
            )?
            .operand("label", ExpressionType::option(ExpressionType::String))?
            .operand("count", ExpressionType::INT64)?
            .operand("small", ExpressionType::Integer(IntegerType::Int32))?
            .operand("ready", ExpressionType::Bool)?
            .operand("price", ExpressionType::Decimal)?
            .operand("due", ExpressionType::Date)?
            .operand("bus", ExpressionType::Bits(8))?
            .build())
    };
    build().expect("fixture schema is valid")
}

pub fn empty_catalog(schema: &ExpressionSchema) -> ExpressionFunctionCatalog {
    ExpressionFunctionCatalog::builder(schema, ExpressionProfile::interactive()).build()
}

pub fn admit_in(schema: &ExpressionSchema, source: &str) -> Result<AdmittedExpression, Error> {
    ExpressionDraft::parse(source)?.admit(
        schema,
        &empty_catalog(schema),
        ExpressionProfile::interactive(),
    )
}

pub fn admit(source: &str) -> Result<AdmittedExpression, Error> {
    admit_in(&schema(), source)
}

pub fn admitted_type(source: &str) -> ExpressionType {
    match admit(source) {
        Ok(admitted) => admitted.result_type().clone(),
        Err(error) => panic!("{source} was refused: {error:?}"),
    }
}

pub fn refusal(source: &str) -> Error {
    match admit(source) {
        Ok(admitted) => panic!("{source} was admitted as {:?}", admitted.result_type()),
        Err(error) => error,
    }
}

pub fn function(
    name: &str,
    parameters: &[(&str, ExpressionType)],
    result: ExpressionType,
    body: &str,
) -> ExpressionFunctionDeclaration {
    ExpressionFunctionDeclaration {
        name: nominal(name),
        parameters: parameters
            .iter()
            .map(|(name, ty)| ((*name).into(), ty.clone()))
            .collect(),
        result,
        body: ExpressionDraft::parse(body).expect("fixture body parses"),
    }
}

pub fn float(value: f64) -> ExpressionValue {
    ExpressionValue::float64(CanonicalF64::from_f64(value)).expect("fixture floats are finite")
}

pub fn meters(value: f64) -> ExpressionValue {
    ExpressionValue::quantity(CanonicalF64::from_f64(value)).expect("fixture lengths are finite")
}

pub fn int(value: i128) -> ExpressionValue {
    ExpressionValue::integer(value)
}

pub fn text(value: &str) -> ExpressionValue {
    ExpressionValue::string(value)
}

pub fn decimal(text: &str) -> ExpressionValue {
    ExpressionValue::decimal(text.parse::<Decimal>().expect("fixture decimal"))
}

pub fn date(text: &str) -> CivilDate {
    text.parse().expect("fixture date")
}

pub fn frame(thickness: f64, material: u32) -> ExpressionValue {
    ExpressionValue::record(vec![meters(thickness), ExpressionValue::variant(material)])
}

/// Values for every operand except `label`, which stays absent.
pub fn inputs() -> ExpressionInputs {
    let bind = || -> Result<ExpressionInputs, Error> {
        Ok(ExpressionInputs::builder(&schema())
            .bind("width", float(2.5))?
            .bind("depth", float(0.5))?
            .bind("clear_width", meters(0.9))?
            .bind("frame", frame(0.01, 0))?
            .bind(
                "members",
                ExpressionValue::list(vec![frame(0.01, 0), frame(0.02, 1), frame(0.03, 0)]),
            )?
            .bind("label", ExpressionValue::none())?
            .bind("count", int(7))?
            .bind("small", int(-3))?
            .bind("ready", ExpressionValue::bool(true))?
            .bind("price", decimal("19.99"))?
            .bind("due", ExpressionValue::date(date("2026-03-01")))?
            .bind("bus", ExpressionValue::bits(8, vec![0b1010_0101])?)?
            .build())
    };
    bind().expect("fixture inputs conform")
}

pub fn evaluate(source: &str) -> ExpressionEvaluation {
    let admitted = admit(source).unwrap_or_else(|error| panic!("{source} was refused: {error:?}"));
    admitted
        .compile()
        .evaluate(&inputs(), &ExpressionProfile::interactive())
}

pub fn value(source: &str) -> ExpressionValue {
    match evaluate(source).into_result() {
        Ok(value) => value,
        Err(error) => panic!("{source} refused at evaluation: {error:?}"),
    }
}

pub fn evaluation_refusal(source: &str) -> Error {
    match evaluate(source).into_result() {
        Ok(value) => panic!("{source} evaluated to {value:?}"),
        Err(error) => error,
    }
}

/// Runs to completion in slices of `quantum` units, returning the final
/// evaluation and how many times it suspended.
pub fn stepped(
    admitted: &AdmittedExpression,
    inputs: &ExpressionInputs,
    quantum: u64,
) -> (ExpressionEvaluation, u64) {
    let mut continuation = admitted
        .compile()
        .start(inputs, &ExpressionProfile::interactive())
        .expect("inputs bind");
    let mut suspensions = 0;
    loop {
        match continuation.step(quantum) {
            ExpressionStep::Complete(evaluation) => return (evaluation, suspensions),
            ExpressionStep::Suspended(next) => {
                suspensions += 1;
                continuation = next;
            }
        }
    }
}
