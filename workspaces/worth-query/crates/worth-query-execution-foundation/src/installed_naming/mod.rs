//! Immutable installed naming catalog and typed execution naming refusals.

mod catalog;
mod denial;
mod output_denial;

pub use catalog::{LoweredExecutionGroupScheme, LoweredExecutionNameSchemeCatalog};
pub use denial::ExecutionNamingDenial;
pub use output_denial::WorthQueryOutputNameDenial;
