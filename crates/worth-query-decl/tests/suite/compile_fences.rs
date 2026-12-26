//! Declarations that would store unfaithful values, skip a required choice
//! or read rows where only keys are available do not compile, and each
//! diagnostic names the fix.

use std::path::Path;

#[test]
fn compile_fences_refuse_unfaithful_declarations_with_actionable_diagnostics() {
    trybuild::TestCases::new().compile_fail("tests/suite/ui/*.rs");
    trybuild::TestCases::new().pass("tests/suite/ui/pass/*.rs");
}

/// The macro crate cannot compile its own example (it may not depend on
/// `worth-query-decl`), so its rustdoc shows this crate's compiled root
/// example verbatim.
#[test]
fn compile_fences_macro_crate_example_is_the_compiled_root_example() {
    let example = |path: &Path| {
        let text = std::fs::read_to_string(path).expect("crate root readable");
        let lines: Vec<_> = text
            .lines()
            .filter(|line| line.starts_with("//!"))
            .collect();
        let start = lines
            .iter()
            .position(|line| line.starts_with("//! ```"))
            .expect("an example opens");
        let end = start
            + 1
            + lines[start + 1..]
                .iter()
                .position(|line| line.starts_with("//! ```"))
                .expect("the example closes");
        lines[start..=end].join("\n")
    };
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let decl = example(&root.join("src/lib.rs"));
    assert_eq!(example(&root.join("../worth-macros/src/lib.rs")), decl);
    assert!(decl.contains("worth_program!"));
}
