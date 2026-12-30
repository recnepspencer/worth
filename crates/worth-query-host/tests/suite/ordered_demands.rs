//! Independent nested demands may run on many workers at once. Their parent
//! answers, records, refuses and is invalidated exactly as if it had
//! demanded them one after another.

mod budgets;
mod contention;
mod footprints;
mod inline_prefix;
mod prepared;
mod principals;
pub(super) mod program;
mod scheduling;
mod sibling_answers;
mod stops;
mod storage_faults;
