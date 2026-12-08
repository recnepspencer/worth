use worth_store::physical_runtime::certification::PhysicalFrameLease;

fn open_decoder(lease: &PhysicalFrameLease) {
    lease.with_owner_decoder(|bytes| bytes.len());
}

fn main() {}
