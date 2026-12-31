use std::num::{NonZeroU64, NonZeroUsize};
use worth_query_host::{CancellationToken, ExecutionBudget};
use worth_query_host::Work;
use worth_query_open::ExecutionRequestPolicy::Serial;
use worth_query_ops::CancellationSource;

fn main() {
    let budget = ExecutionBudget::bounded(NonZeroU64::MIN, NonZeroU64::MIN);
    let _root = Work::new(Serial, budget, CancellationSource::new().token());
    let _default = CancellationToken::default();
    let _never = CancellationToken::never();
    let _pool = worth_query_host::ExecPool::new(NonZeroUsize::MIN);
    let _issued =
        worth_query_host::issue_root_work(Serial, budget, CancellationSource::new().token());
    let _forever = worth_query_host::uncancellable_token();
    let _unmetered = worth_query_host::unbounded_budget();
}
