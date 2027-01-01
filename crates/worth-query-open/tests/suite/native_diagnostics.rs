//! Snapshot complete rustc short-format diagnostics in one check-only build.
//! Keep the legacy multi-error trybuild cases in suite/ui at full verbosity.
use std::{collections::BTreeSet, fmt::Write, fs, path::Path, process::Command};

#[test]
fn native_declaration_errors_are_single_short_and_named() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let ui = root.join("tests/ui");
    let target = std::env::current_exe().unwrap();
    let target = target.ancestors().nth(3).unwrap();
    // Use the same isolated Cargo cache and nextest group as trybuild.
    // A concurrent build in the checkout must not consume the UI timeout.
    let project = target.join("tests/native-ui");
    fs::create_dir_all(&project).unwrap();
    let mut manifest=String::from("[workspace]\n[package]\nname=\"native-ui\"\nedition=\"2024\"\nversion=\"0.0.0\"\n[dependencies]\n");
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
    let output = Command::new(env!("CARGO"))
        .current_dir(&project)
        .env("CARGO_TARGET_DIR", target.join("tests/trybuild"))
        .args([
            "check",
            "--quiet",
            "--offline",
            "--bins",
            "--keep-going",
            "--color=never",
            "--message-format=short",
        ])
        .output()
        .unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(!output.status.success());
    for path in cases {
        let file = path.file_name().unwrap().to_str().unwrap();
        let lines: Vec<_> = stderr
            .lines()
            .filter_map(|s| s.find(file).map(|at| &s[at..]))
            .collect();
        let actual = lines.join("\n");
        assert_eq!(actual.matches(": error").count(), 1, "{file}\n{stderr}");
        assert!(lines.len() <= 8, "{actual}");
        assert!(
            !actual.contains("_, _, _") && !actual.contains("__") && !actual.contains("JobRun"),
            "{actual}"
        );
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
            fs::read_to_string(path.with_extension("stderr")).unwrap(),
            format!("{actual}\n")
        );
    }
}
