//! Advance the Memory Home's original World close, retaining it on refusal.
use super::*;

pub(super) fn finish<Schema: ApplicationSchema, Program: 'static>(
    query: WorthQueryPreparedHomeQuery<Schema, Program>,
    request: &ExecutionRequest<'_, '_>,
) -> Result<WorthQueryApplicationHomeClosed, WorthQueryApplicationHomeCloseRefused<Schema, Program>>
{
    match query.finish_memory_world_close(request) {
        Ok((report, retired_query)) => Ok(WorthQueryApplicationHomeClosed {
            outcome: WorthQueryApplicationHomeCloseReport::Memory(report),
            retired_query: Some(retired_query),
        }),
        Err((query, cause)) => Err(WorthQueryApplicationHomeCloseRefused::from_custody(
            CloseCustody::MemoryWorld {
                query,
                cause: ApplicationHomeCloseDenial::World(cause).into(),
            },
        )),
    }
}
