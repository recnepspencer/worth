//! Retained fact and key ownership under the selected allocation policy.
use std::cell::RefCell;
use worth_execution::{ExecutionAllocationDenial, ExecutionArray};

pub mod canonical_key;
pub mod control;
pub mod directory;
pub mod endpoints;
pub mod fact_store;
pub mod handoff;
pub mod run;
pub mod storage;
pub mod streaming;

pub use canonical_key::AdmittedFactKey;
pub use control::StorageControl;

pub use storage::RetainedFactStore;

pub type Slot<T> = RefCell<Option<RetainedFact<T>>>;

/// Algorithmic author/merge granule, not an admission or request count limit.
pub const AUTHOR_CHUNK: usize = 32;

pub struct RetainedFact<T> {
    pub key: AdmittedFactKey,
    pub value: T,
    pub ordinal: usize,
}

/// Layout covers inline slots only; T's nested owned heaps need their own owner.
type Slots<T> = ExecutionArray<Slot<T>>;

pub use fact_store::{AuthoringSourceFacts, RetainedSourceFactValues, RetainedSourceFacts};

mod court_doors_for_test;
