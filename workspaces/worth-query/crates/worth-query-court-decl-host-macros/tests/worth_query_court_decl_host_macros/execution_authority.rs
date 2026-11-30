//! The leased courts compose their Homes with one process execution service.
use std::num::NonZeroUsize;
use std::sync::{Arc, OnceLock};
use worth_query_host::facade::runtime::{ExecutionAuthority, ExecutionAuthorityConfig};

pub(crate) fn process_execution_authority() -> Arc<ExecutionAuthority> {
    static AUTHORITY: OnceLock<Arc<ExecutionAuthority>> = OnceLock::new();
    Arc::clone(AUTHORITY.get_or_init(|| {
        Arc::new(
            ExecutionAuthority::try_construct(ExecutionAuthorityConfig {
                max_workers: NonZeroUsize::new(2).unwrap(),
                charged_memory_bytes: None,
            })
            .expect("the court process installs one execution authority"),
        )
    }))
}
