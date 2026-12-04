use crate::computation_denial::WorthQueryManagedComputationResourceDenial as Resource;

#[derive(Debug)]
pub enum CallSequenceDenial {
    Resource(Resource),
    InvalidEdit,
    Storage(worth_execution::ExecutionOrderedMapDenial),
}

impl From<Resource> for CallSequenceDenial {
    fn from(cause: Resource) -> Self {
        Self::Resource(cause)
    }
}

impl From<worth_execution::ExecutionOrderedMapDenial> for CallSequenceDenial {
    fn from(cause: worth_execution::ExecutionOrderedMapDenial) -> Self {
        Self::Storage(cause)
    }
}
