// Userland reaches a long field through the facades alone: the module that
// classifies and spills a row's bytes and the log a commit is written to
// are private to their packages, so naming either does not compile.
use worth_relational::rows::spill::SpillRef;
use worth_store::wal::WalLog;

fn main() {
    let _: Option<(SpillRef, WalLog)> = None;
}
