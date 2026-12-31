//! The refusal type stays small, and consumers reach every capability
//! through this crate and `worth-query-decl` alone.

use worth_query_host::Error;

#[test]
fn front_door_error_fits_in_sixty_four_bytes() {
    assert!(
        std::mem::size_of::<Error>() <= 64,
        "Error is {} bytes",
        std::mem::size_of::<Error>()
    );
    assert!(std::mem::size_of::<Result<(), Error>>() <= 64);
}

#[test]
fn consumer_manifest_names_only_the_facade_crates() {
    let manifest = include_str!("../../../../packages/worth-review-pkg/Cargo.toml");
    let deps: Vec<&str> = (manifest.lines())
        .skip_while(|line| !line.starts_with("[dependencies]"))
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .filter_map(|line| {
            line.split(['.', '=', ' '])
                .next()
                .filter(|name| !name.is_empty())
        })
        .collect();
    assert!(!deps.is_empty());
    for dep in deps {
        assert!(
            matches!(
                dep,
                "worth-query-decl" | "worth-query-host" | "worth-query-ops" | "worth-macros"
            ),
            "consumer depends on {dep}"
        );
    }
}
