//! The typed expression language: bounded parsing, admission into canonical
//! typed meaning, installed expression functions, and pure metered
//! evaluation over sealed input snapshots.
//!
//! Evaluation is bitwise deterministic: values are ordered canonically,
//! every step is charged before it runs, and binary64 arithmetic rounds once
//! per operation on every supported target.
//!
//! ```
//! use worth_expr::{
//!     ExpressionDraft, ExpressionFunctionCatalog, ExpressionInputs, ExpressionProfile,
//!     ExpressionSchema, ExpressionType, ExpressionValue,
//! };
//! use worth_value::{CivilDate, Decimal};
//!
//! let schema = ExpressionSchema::builder()
//!     .operand("price", ExpressionType::Decimal)?
//!     .operand("due", ExpressionType::Date)?
//!     .build();
//! let catalog = ExpressionFunctionCatalog::builder(&schema, ExpressionProfile::interactive()).build();
//! let source = r#"due <= due ? quantize(price * decimal("1.2"), 2, Rounding::NearestEven) : price"#;
//! let admitted = ExpressionDraft::parse(source)?.admit(&schema, &catalog, ExpressionProfile::interactive())?;
//! let inputs = ExpressionInputs::builder(&schema)
//!     .bind("price", ExpressionValue::decimal("10.05".parse()?))?
//!     .bind("due", ExpressionValue::date(CivilDate::from_ymd(2026, 3, 1)?))?
//!     .build();
//! let evaluation = admitted.compile().evaluate(&inputs, &ExpressionProfile::interactive());
//! assert_eq!(evaluation.into_result()?.as_decimal(), Some("12.06".parse::<Decimal>()?));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

#![forbid(unsafe_code)]

#[cfg(not(any(
    target_arch = "x86_64",
    target_arch = "aarch64",
    target_arch = "wasm32"
)))]
compile_error!("worth-expr supports only x86-64, AArch64, and wasm32 targets");

mod admission;
mod admitted;
mod builtins;
mod conjuncts;
mod draft;
mod error;
mod evaluation;
mod functions;
mod identity;
mod installation;
mod native;
mod numeric;
mod profile;
mod program;
mod source_map;
mod syntax;
mod types;
mod width;

pub use admitted::AdmittedExpression;
pub use conjuncts::{BoundComparison, BoundLiteral, OperandBound};
pub use draft::ExpressionDraft;
pub use error::{Error, Occurrence, Resource};
pub use evaluation::{
    CompiledExpression, ExpressionConsumption, ExpressionCost, ExpressionEvaluation,
    ExpressionInputs, ExpressionInputsBuilder, ExpressionPathStep, ExpressionRead,
    ExpressionReadKind, ExpressionValue,
};
pub use functions::{ExpressionFunctionCatalog, InstalledExpressionFunction};
pub use identity::ExpressionProgramIdentity;
pub use installation::{ExpressionFunctionCatalogBuilder, ExpressionFunctionDeclaration};
pub use profile::ExpressionProfile;
pub use source_map::{ExpressionSourceMap, SourceOrigin, SourceSpan};
pub use types::{
    BaseDimension, ExpressionDimension, ExpressionEnumDeclaration, ExpressionRecordDeclaration,
    ExpressionSchema, ExpressionSchemaBuilder, ExpressionType, ExpressionTypeName, IntegerType,
};
