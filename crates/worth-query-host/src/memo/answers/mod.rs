//! Installed questions and what keeps their answers. A question names one
//! recipe and its operands. The answer rests on the reads the recipe made
//! itself, and on the digest of every answer it was given.
mod answer;
pub(crate) use answer::{column_of, inspect as inspect_answer, install_families};
pub use answer::{Standing, StandingAnswer};
pub(crate) use worth_query_runtime::Asking;
mod answer_line;
mod approved_case;
mod asking;
pub(crate) use asking::installed;
pub(crate) use fold::register_part_folds;
pub(crate) use stats::question_stats;
mod blobs;
mod recording;
pub use recording::{FunctionRead, Reads};
mod dependencies;
mod disclosure;
use disclosure::MemoDisclosure;
mod display;
pub use display::{DisplayQuestion, JobEnd, JobStanding, JobTicket};
mod engine;
mod fields;
mod fold;
mod names;
mod native;
mod neighbors;
pub use native::{
    Answer, CacheDisposition, ChildrenOf, CursorAt, CursorEntity, Disclose, Explained,
    OrderedChildren, Read, ReadRefusal, ReadStop,
};
pub use neighbors::NeighborIds;
mod persisted;
pub(crate) use persisted::capture_gesture;
pub(crate) use persisted::MemoWriter;
mod predicates;
mod record;
mod stats;
pub(super) mod trace;

use super::{PinnedCore, ReadHead};
use crate::home::Pinned;
use crate::Error;
pub(super) use recording::Recording;
