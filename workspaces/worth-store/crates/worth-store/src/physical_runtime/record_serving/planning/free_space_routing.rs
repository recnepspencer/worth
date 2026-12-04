mod reader;
mod successor;

pub(in crate::physical_runtime::record_serving) use reader::FreeSpaceReader;
pub(in crate::physical_runtime::record_serving) use successor::{
    free_space_repack_bytes, plan_free_space_successor, FreeSpacePublicationPlan,
    FreeSpaceSuccessorRequest, FreeSpaceUpdate,
};
