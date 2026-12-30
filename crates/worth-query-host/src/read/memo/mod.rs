//! Installed questions and what keeps their answers. A question names one
//! recipe and its operands. The answer rests on the reads the recipe made
//! itself, and on the digest of every answer it was given.
mod answer;
pub(crate) use answer::{column_of, inspect as inspect_answer, Asking};
pub use answer::{CurrentAnswer, RetiredAnswer, Standing};
mod answer_line;
mod approved_case;
pub use approved_case::{AnswerRef, CaseOutput};
mod asking;
pub(crate) use asking::installed;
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
mod neighbours;
mod persisted;
pub use persisted::MemoWriter;
mod predicates;
mod record;
mod stats;
pub(super) mod trace;

use super::{PinnedCore, PinnedSnapshot};
use crate::home::Pinned;
use crate::Error;
use confined::ConfinedCore;
