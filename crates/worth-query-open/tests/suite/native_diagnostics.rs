//! Snapshot every line of rustc's default human diagnostics, including help and notes.
use std::{collections::BTreeSet, fmt::Write, fs, path::Path, process::Command};

#[test]
fn native_declaration_errors_are_single_and_named() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let ui = root.join("tests/ui");
    let target = std::env::current_exe().unwrap();
    let target = target.ancestors().nth(3).unwrap();
    // Use the same isolated Cargo cache and nextest group as trybuild.
    // A concurrent build in the checkout must not consume the UI timeout.
    let project = target.join("tests/native-ui");
    fs::create_dir_all(&project).unwrap();
    let mut manifest = String::from(
        "[workspace]\n[package]\nname=\"native-ui\"\nedition=\"2024\"\nversion=\"0.0.0\"\n[dependencies]\n",
    );
    for name in ["worth-query-decl", "worth-query-host"] {
        writeln!(
            manifest,
            "{name}={{path={:?}}}",
            root.parent().unwrap().join(name)
        )
        .unwrap();
    }
    let mut cases = BTreeSet::new();
    let mut snapshots = BTreeSet::new();
    for entry in fs::read_dir(&ui).unwrap() {
        let path = entry.unwrap().path();
        match path.extension().and_then(|s| s.to_str()) {
            Some("rs") => {
                cases.insert(path);
            }
            Some("stderr") => {
                snapshots.insert(path.with_extension("rs"));
            }
            _ => {}
        }
    }
    assert!(!cases.is_empty());
    assert_eq!(snapshots, cases);
    for path in &cases {
        writeln!(
            manifest,
            "[[bin]]\nname={:?}\npath={path:?}",
            path.file_stem().unwrap()
        )
        .unwrap();
    }
    fs::write(project.join("Cargo.toml"), manifest).unwrap();
    fs::copy(root.join("../../Cargo.lock"), project.join("Cargo.lock")).unwrap();
    let workspace = root.parent().unwrap().parent().unwrap();
    let prefix = format!("{}/", workspace.display().to_string().replace('\\', "/"));
    // Cargo deduplicates explanations across bins. Give each input its full
    // diagnostic while sharing the compiled dependencies across all cases.
    for path in cases {
        let bin = path.file_stem().unwrap().to_str().unwrap();
        let output = Command::new(env!("CARGO"))
            .current_dir(&project)
            .env("CARGO_TARGET_DIR", target.join("tests/trybuild"))
            .args([
                "check",
                "--quiet",
                "--offline",
                "--color=never",
                "--message-format=human",
                "--bin",
                bin,
            ])
            .output()
            .unwrap();
        assert!(!output.status.success(), "{bin} compiled");
        let stderr = String::from_utf8(output.stderr).unwrap();
        let actual = diagnostic(&stderr, bin, &prefix);
        assert_eq!(
            actual
                .lines()
                .filter(|line| line.starts_with("error"))
                .count(),
            1,
            "{actual}"
        );
        assert!(
            actual.contains(&format!("--> crates/worth-query-open/tests/ui/{bin}.rs:")),
            "{actual}"
        );
        assert!(actual.lines().count() <= 28, "{actual}");
        for noise in ["_, _, _", "__", "JobRun", "Assignment<"] {
            assert!(!actual.contains(noise), "{actual}");
        }
        for name in ["FieldRef<", "WritesField<", "WritableField<", "GroupField<"] {
            for suffix in actual.split(name).skip(1) {
                let arguments = suffix.split('>').next().unwrap();
                assert!(
                    !arguments
                        .split(',')
                        .any(|a| a.trim().parse::<u16>().is_ok()),
                    "{actual}"
                );
            }
        }
        assert_eq!(
            fs::read_to_string(path.with_extension("stderr"))
                .unwrap()
                .replace("\r\n", "\n"),
            format!("{actual}\n")
        );
    }
}

// Compare the full human diagnostic. Only location headers use repository
// paths. Backslashes in excerpts, notes and help are part of the contract.
fn diagnostic(stderr: &str, bin: &str, prefix: &str) -> String {
    let mut lines = stderr.lines();
    let footer =
        format!("error: could not compile `native-ui` (bin \"{bin}\") due to 1 previous error");
    assert_eq!(lines.next_back(), Some(footer.as_str()), "{stderr}");
    lines
        .map(|line| {
            if line.trim_start().starts_with("--> ") || line.trim_start().starts_with("::: ") {
                line.replace('\\', "/").replace(prefix, "")
            } else {
                line.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
        .trim_end()
        .to_owned()
}

#[test]
fn windows_diagnostics_preserve_backslashes_outside_location_headers() {
    let stderr = concat!(
        "error: bad input\r\n",
        "  --> C:\\Work Tree\\input.rs:1:2\r\n",
        "  ::: C:\\Work Tree\\bound.rs:3:4\r\n",
        "1 | \"a\\nb\"\r\n",
        "error: could not compile `native-ui` (bin \"input\") due to 1 previous error\r\n"
    );
    assert_eq!(
        diagnostic(stderr, "input", "C:/Work Tree/"),
        "error: bad input\n  --> input.rs:1:2\n  ::: bound.rs:3:4\n1 | \"a\\nb\""
    );
}
