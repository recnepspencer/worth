//! Whether a memoized reading reused a recorded output, as the home's
//! operator learns it from the memo's hit count: the reading itself never
//! tells its reader.

use worth_query_host::Home;

/// What the memo did for one reading.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Memo {
    Produced,
    Reused,
}

/// `read`'s answer and whether the memo reused an output for it.
pub fn observed<P: worth_query_decl::lowering::ProgramScope, R>(
    home: &Home<P>,
    read: impl FnOnce() -> R,
) -> (R, Memo) {
    let hits = worth_query_ops::OpsHome::new(home)
        .memo_stats()
        .unwrap()
        .hits;
    let answer = read();
    let memo = match worth_query_ops::OpsHome::new(home)
        .memo_stats()
        .unwrap()
        .hits
        > hits
    {
        true => Memo::Reused,
        false => Memo::Produced,
    };
    (answer, memo)
}
