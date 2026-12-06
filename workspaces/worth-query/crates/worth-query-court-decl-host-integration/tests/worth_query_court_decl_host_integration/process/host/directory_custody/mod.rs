mod idempotency;
mod ownership;
mod pinned_content;
mod program;
mod schema;

use program::{Directory, Put, ReadBytes, ENTRY};

fn put(bytes: &[u8]) -> Put {
    Put {
        id: ENTRY,
        bytes: bytes.to_vec(),
    }
}
