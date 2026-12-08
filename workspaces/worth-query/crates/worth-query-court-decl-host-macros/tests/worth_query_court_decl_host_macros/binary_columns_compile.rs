//! Compile the public declarations through the same facade used by the court.
use crate::test_directory::TestDirectory;
use std::{path::Path, process::Command};

#[test]
fn binary_column_declarations_refuse_ambiguous_or_unmetered_wire_formats() {
    for (declaration, diagnostic) in [
        ("struct Orders(Vec<()>);", "at least one wire byte"),
        ("enum Orders { Pending }", "needs an explicit"),
        (
            "enum Orders { #[worth_binary(tag = 1)] Pending, #[worth_binary(tag = 1)] Sent }",
            "duplicate WorthBinaryValue enum tag",
        ),
        (
            "enum Orders { #[worth_binary(tag = 300)] Pending }",
            "must fit tag_repr = u8",
        ),
        ("struct Orders(f64);", "CanonicalF64"),
        ("struct Orders(Vec<Orders>);", "cycle detected"),
    ] {
        check(
            &format!(
                r#"
use worth_query_decl::facade::WorthBinaryValue;
#[derive(WorthBinaryValue)]
#[worth_binary(namespace = "orders.value", max_bytes = 64)]
{declaration}
"#
            ),
            Some(diagnostic),
        );
    }
    check(
        r#"
use worth_query_decl::facade::WorthBinaryValue;
#[derive(WorthBinaryValue)]
#[worth_binary(namespace = "orders.unbounded")]
struct Orders(Vec<u8>);
"#,
        Some("variable-length WorthBinaryValue requires"),
    );
}

#[test]
fn ordered_indexes_admit_native_coordinates_and_refuse_binary_columns() {
    let index = r#"
use worth_query_host::facade::ordered_index::WorthQueryOrderedCoord;
fn require_coordinate<T: WorthQueryOrderedCoord>() {}
"#;
    check(
        &format!("{index} fn example() {{ require_coordinate::<u64>(); }}"),
        None,
    );
    check(
        &format!(
            r#"
{index}
use worth_query_decl::facade::WorthBinaryValue;
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, WorthBinaryValue)]
#[worth_binary(namespace = "orders.payload")]
struct ColumnValue(u64);
fn example() {{ require_coordinate::<ColumnValue>(); }}
"#
        ),
        Some("ColumnValue: WorthQueryOrderedCoord"),
    );
}

fn check(source: &str, expected: Option<&str>) {
    let directory = TestDirectory::new(std::thread::current().name().unwrap());
    let path = directory.path().join("declaration.rs");
    std::fs::write(&path, source).unwrap();
    let executable = std::env::current_exe().unwrap();
    let dependencies = executable.parent().unwrap();
    let output = Command::new("rustc")
        .args(["--edition=2024", "--crate-type=lib", "--emit=metadata"])
        .arg(&path)
        .arg("--out-dir")
        .arg(directory.path())
        .arg("-L")
        .arg(format!("dependency={}", dependencies.display()))
        .args(["--extern", &load_facade(dependencies, "worth_query_decl")])
        .args(["--extern", &load_facade(dependencies, "worth_query_host")])
        .output()
        .unwrap();
    let diagnostics = String::from_utf8(output.stderr).unwrap();
    if let Some(expected) = expected {
        assert!(!output.status.success(), "compiled: {source}");
        assert!(diagnostics.contains(expected), "{expected}: {diagnostics}");
    } else {
        assert!(output.status.success(), "{diagnostics}");
    }
}

fn load_facade(dependencies: &Path, name: &str) -> String {
    let prefix = format!("lib{name}-");
    let path = std::fs::read_dir(dependencies)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.file_name().is_some_and(|file| {
                let file = file.to_string_lossy();
                file.starts_with(&prefix) && file.ends_with(".rlib")
            })
        })
        .max_by_key(|path| std::fs::metadata(path).unwrap().modified().unwrap())
        .unwrap();
    format!("{name}={}", path.display())
}
