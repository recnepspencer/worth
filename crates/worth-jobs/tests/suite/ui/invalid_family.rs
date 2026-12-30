#[path = "sealed_surface_valid.rs"]
mod valid;

use valid::{Answer, Artifact};
use worth_query_decl::{BlobField, EntityRef, WorthSchema};

#[derive(WorthSchema)]
#[worth(entity = "ui.bad_target", part_of = Artifact, key(n))]
struct WrongTarget {
    owner: EntityRef<Artifact>,
    n: u64,
    #[worth(payload)] data: BlobField<u64>,
}

#[derive(WorthSchema)]
#[worth(entity = "ui.bad_key", part_of = Answer, key(n, n))]
struct Duplicate { owner: EntityRef<Answer>, n: u32 }

#[derive(WorthSchema)]
#[worth(entity = "ui.wide", part_of = Answer, key(n, m))]
struct Wide { owner: EntityRef<Answer>, n: u64, m: u32 }

#[derive(WorthSchema)]
#[worth(entity = "ui.missing", part_of = Answer, key(m))]
struct Missing { owner: EntityRef<Answer>, n: u64 }

#[derive(WorthSchema)]
#[worth(entity = "ui.no_owner", part_of = Answer, key(n))]
struct MissingOwner { n: u64, #[worth(payload)] data: BlobField<u64> }

#[derive(WorthSchema)]
#[worth(entity = "ui.no_payload", part_of = Answer, key(n))]
struct MissingPayload { owner: EntityRef<Answer>, n: u64 }

#[derive(WorthSchema)]
#[worth(entity = "ui.split", part_of = Answer, key(n), disclosed_with = Artifact)]
struct SplitOwner { owner: EntityRef<Answer>, n: u64, #[worth(payload)] data: BlobField<u64> }

fn main() {}
