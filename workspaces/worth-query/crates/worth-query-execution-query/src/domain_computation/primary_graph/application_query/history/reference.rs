//! Blinds runtime history references before they cross a disclosure boundary.

use std::{hash::{BuildHasher, RandomState}, sync::LazyLock};
use sha2::{Digest, Sha256};
use worth_query_declaration::facade::application_query::HistoryRefValue;
use worth_runtime_world::facade::CompositeCommitIdentity;

pub(super) fn occurrence_reference(commit: &CompositeCommitIdentity) -> HistoryRefValue {
    let owner = commit.owner_identity();
    let Some(durable) = owner.durable() else {
        return blind_reference(b"occurrence", [owner.get(), commit.ordinal()]);
    };
    let mut digest = Sha256::new();
    digest.update(b"worth-query:history-reference:v1:durable-occurrence");
    digest.update(durable.home().bytes());
    digest.update(durable.slot().get().to_le_bytes());
    digest.update(commit.ordinal().to_le_bytes());
    HistoryRefValue::from_opaque_bytes(digest.finalize().into())
}

pub(super) fn blind_reference(domain: &[u8], coordinates: [u64; 2]) -> HistoryRefValue {
    // A per-process secret blind prevents the ordinal's small domain from
    // being enumerable from wire values. These references confer no permission.
    static SECRET: LazyLock<[u8; 32]> = LazyLock::new(|| {
        let mut key = [0; 32];
        for (index, part) in key.chunks_exact_mut(8).enumerate() {
            part.copy_from_slice(&RandomState::new().hash_one(index).to_le_bytes());
        }
        key
    });
    let mut digest = Sha256::new();
    digest.update(b"worth-query:history-reference:v1");
    digest.update(domain);
    digest.update(*SECRET);
    for coordinate in coordinates {
        digest.update(coordinate.to_le_bytes());
    }
    HistoryRefValue::from_opaque_bytes(digest.finalize().into())
}
