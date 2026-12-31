//! Installed questions and what keeps their answers. A question names one
//! recipe and its operands. The answer rests on the reads the recipe made
//! itself, and on the digest of every answer it was given.
mod answer;
pub(crate) use answer::{column_of, inspect as inspect_answer, install_families};
pub use answer::{CurrentAnswer, RetiredAnswer, Standing};
pub(crate) use worth_query_runtime::Asking;
mod answer_line;
mod approved_case;
mod asking;
pub(crate) use asking::installed;
pub(crate) use fold::register_part_folds;
pub(crate) use stats::question_stats;
mod blobs;
mod confined;
pub use confined::Confined;
mod dependencies;
mod disclosure;
use disclosure::MemoDisclosure;
mod display;
pub use display::{DisplayProducer, DisplayQuestion, JobEnd, JobStanding, JobTicket};
mod engine;
mod fields;
mod fold;
mod names;
mod neighbors;
mod persisted;
pub(crate) use persisted::capture_gesture;
pub use persisted::MemoWriter;
mod predicates;
mod record;
mod stats;
pub(super) mod trace;

use super::{PinnedCore, PinnedSnapshot};
use crate::home::Pinned;
use crate::Error;
use confined::ConfinedCore;
