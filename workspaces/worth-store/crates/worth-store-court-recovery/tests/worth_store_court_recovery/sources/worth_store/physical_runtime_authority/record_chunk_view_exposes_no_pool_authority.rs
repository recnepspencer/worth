use worth_store::physical_runtime::PhysicalRecordChunkView;

fn reach_pool(view: PhysicalRecordChunkView<'_>) {
    let _: &worth_store::physical_runtime::certification::PhysicalFrameLease = &*view;
}

fn main() {}
