use worth_query_decl::{InlineBytes, WorthEntity, WorthIndex};

#[derive(WorthEntity)]
#[worth(name = "acme.blob")]
pub struct BlobRow {
    pub digest: InlineBytes<32>,
}

#[derive(WorthIndex)]
#[worth(name = "acme.blob_by_digest", on = BlobRow, ordered(digest))]
pub struct BlobByDigest;

fn main() {}
