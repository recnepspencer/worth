//! Real-crate Family 1 fence: external crates cannot hand-construct `RelationalResidencyLease`.
use std::marker::PhantomData;
use worth_relational_storage::internal_port::storage::residency::{
    Head, RelationalResidencyLease,
};

fn forge_lease() -> RelationalResidencyLease<Head> {
    RelationalResidencyLease {
        custody: todo!(),
        region: todo!(),
        level: PhantomData,
    }
}

fn main() {}
