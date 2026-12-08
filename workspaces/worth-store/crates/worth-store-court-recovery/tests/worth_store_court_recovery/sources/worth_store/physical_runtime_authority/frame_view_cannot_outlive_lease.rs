use worth_store::physical_runtime::certification::PhysicalFrameLease;

fn escape_frame_bytes(lease: PhysicalFrameLease) -> &'static [u8] {
    &lease
}

fn main() {}
