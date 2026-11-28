// Family 2: External crates cannot hand-construct opaque ExtentAllocationGeneration structs.
use worth_store_physical_format::ExtentAllocationGeneration;

pub fn forge_extent_allocation_generation() {
    let _gen = ExtentAllocationGeneration {
        root_publication_generation: 1,
        extent_fence_seq: 2,
    };
}

fn main() {}
