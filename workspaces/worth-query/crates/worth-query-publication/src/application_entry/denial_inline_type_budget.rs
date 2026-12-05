//! Unit-only layout evidence; constructs no runtime, proof or authority.
use super::*;

pub(crate) fn collect(census: &mut crate::inline_type_sizes::Census) {
    {
        let _owner = census.owner::<WorthQueryApplicationRequestMutationDenialKind>(
            "workspaces/worth-query/crates/worth-query-publication/src/application_entry/denial.rs",
            "WorthQueryApplicationRequestMutationDenialKind",
            128 * 1024,
        );
    }
    {
        let _owner = census.owner::<WorthQueryApplicationRequestMutationDenial>(
            "workspaces/worth-query/crates/worth-query-publication/src/application_entry/denial.rs",
            "WorthQueryApplicationRequestMutationDenial",
            128 * 1024,
        );
    }
}

#[test]
fn request_query_denial_fits_in_a_small_result() {
    let size = std::mem::size_of::<WorthQueryApplicationRequestQueryDenial>();
    assert!(
        size <= 128,
        "query denial exceeds the default Clippy threshold: {size} bytes"
    );
}
