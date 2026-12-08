//! The maintained reachability closure that membership and inheritance
//! decisions can read instead of traversing.

mod delta;
mod index;
mod maintain;

pub use delta::{ClosureDelta, ClosureUpdate};
pub use index::{ClosureIndex, DEFAULT_REDERIVE_BUDGET};
