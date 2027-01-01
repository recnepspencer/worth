//! Governed program admission and required producers.
//!
//! A host binds its implementations before lowering a program.
//! ```
//! use worth_query_settle::SettlementBindings;
//! let bindings = SettlementBindings::default();
//! ```
#![forbid(unsafe_code)]

mod error;
mod kernel;
mod produce;
mod rules;
mod schema;

use error::Error;
pub use error::Error as SettleError;
pub use produce::{
    Below, Departing, EarlierReads, Followed, NamePlan, PathStep, ProducerReads, ProducerStop,
    Reached, RowSet, SettlementBindings, Slot, Unproduced,
};
pub use schema::{
    answer_aspect, bounds, check_written, digest_u32_after_u64, digest_u64, empty_slot, evaluate,
    fold_fields, grown, holds, installed_fold, ordered_value, reach, AspectLayout, AspectWrite,
    End, EntityLayout, FieldSlot, HomeLayout, Lowered, LoweredIndex, Predicate, RowState,
    SettledWork, SettlementConfinement, Settling, UndecidedReason, Window, Written,
};
