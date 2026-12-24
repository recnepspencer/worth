//! Compile-fence checks for `worth-jobs`'s sealed types (`JobLeaseToken`,
//! `complete_job` admission typing, and `PluginSession`).
//!
//! Runs `rustc --emit=metadata` directly against the already-built artifacts in
//! this test run's target directory instead of spawning a second `trybuild`
//! workspace build of `aws-lc-sys` and all transitive dependencies.
use std::collections::BTreeMap;
use std::env;
use std::error::Error as StdError;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::thread;

type TestResult<T = ()> = Result<T, Box<dyn StdError>>;

const EXTERN_CRATES: [&str; 3] = ["worth_jobs", "worth_query_decl", "worth_query_host"];

struct CompileFailCase {
    crate_name: &'static str,
    path: &'static str,
    expected_snippets: &'static [&'static str],
}

const COMPILE_FAIL_CASES: [CompileFailCase; 4] = [
    CompileFailCase {
        crate_name: "ui_forged_token",
        path: "tests/suite/ui/forged_token.rs",
        expected_snippets: &[
            "cannot construct `JobLeaseToken` with struct literal syntax due to private fields",
            "private field",
            "`home`, `epoch`, `agent`, `purpose`, `kind` and `expires_at`",
        ],
    },
    CompileFailCase {
        crate_name: "ui_unverified_lease",
        path: "tests/suite/ui/unverified_lease.rs",
        expected_snippets: &[
            "error[E0308]: mismatched types",
            "expected `JobLeaseToken`, found `SignedJobLease`",
        ],
    },
    CompileFailCase {
        crate_name: "ui_undeclared_admission",
        path: "tests/suite/ui/undeclared_admission.rs",
        expected_snippets: &[
            "error[E0277]: `Desk` does not declare `Stray` as `worth_query_decl::Action`",
            "Listed<worth_query_decl::Action, Stray>",
        ],
    },
    CompileFailCase {
        crate_name: "ui_plugin_session_escape",
        path: "tests/suite/ui/plugin_session_escape.rs",
        expected_snippets: &[
            "error[E0599]: no method named `governance` found for reference `&PluginSession<P>`",
            "error[E0599]: no method named `storage` found for reference `&PluginSession<P>`",
            "error[E0599]: no method named `home` found for reference `&PluginSession<P>`",
            "error[E0616]: field `session` of struct `PluginSession` is private",
        ],
    },
];

struct CompilerEnv {
    rustc: OsString,
    deps_dir: PathBuf,
    externs: BTreeMap<&'static str, PathBuf>,
}

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> TestResult<Self> {
        let dir = env::temp_dir().join(format!("worth-jobs-sealed-surface-{}", std::process::id()));
        fs::create_dir_all(&dir)?;
        Ok(Self(dir))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.0));
    }
}

fn resolve_compiler_env() -> TestResult<CompilerEnv> {
    let exe = env::current_exe()?;
    let deps_dir = exe
        .parent()
        .ok_or("test binary has no parent deps directory")?
        .to_path_buf();
    let profile_dir = deps_dir
        .parent()
        .ok_or("deps directory has no parent profile directory")?;
    let profile_name = profile_dir
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("profile directory has non-UTF-8 name")?;

    let cargo = env::var_os("CARGO").unwrap_or_else(|| OsString::from("cargo"));
    let mut cmd = Command::new(cargo);
    cmd.current_dir(env!("CARGO_MANIFEST_DIR")).args([
        "build",
        "--lib",
        "-p",
        "worth-jobs",
        "--offline",
        "--message-format=json",
    ]);
    match profile_name {
        "debug" => {}
        "release" => {
            cmd.arg("--release");
        }
        other => {
            cmd.args(["--profile", other]);
        }
    }
    if let Some(target_or_root) = profile_dir.parent()
        && !target_or_root.join(".rustc_info.json").exists()
        && let Some(root) = target_or_root.parent()
        && root.join(".rustc_info.json").exists()
        && let Some(triple) = target_or_root.file_name().and_then(|n| n.to_str())
    {
        cmd.args(["--target", triple]);
    }

    let output = cmd.output()?;
    assert!(
        output.status.success(),
        "cargo artifact lookup failed:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let externs = parse_externs(&String::from_utf8(output.stdout)?)?;
    let rustc = env::var_os("RUSTC").unwrap_or_else(|| OsString::from("rustc"));
    Ok(CompilerEnv {
        rustc,
        deps_dir,
        externs,
    })
}

fn parse_externs(stdout: &str) -> TestResult<BTreeMap<&'static str, PathBuf>> {
    let mut externs = BTreeMap::new();
    for line in stdout.lines() {
        if !line.contains("\"reason\":\"compiler-artifact\"")
            || !line.contains("\"crate_types\":[\"lib\"]")
        {
            continue;
        }
        for name in EXTERN_CRATES {
            let needle = format!("\"name\":\"{name}\"");
            if line.contains(&needle)
                && let Some(rlib) = extract_first_rlib(line)
            {
                externs.insert(name, PathBuf::from(rlib));
            }
        }
    }
    for name in EXTERN_CRATES {
        assert!(
            externs.contains_key(name),
            "missing compiled .rlib artifact for `{name}` in cargo metadata"
        );
    }
    Ok(externs)
}

fn extract_first_rlib(line: &str) -> Option<String> {
    let (_, after_key) = line.split_once("\"filenames\":[")?;
    let mut rest = after_key;
    while let Some(path) = parse_json_string(&mut rest) {
        if path.ends_with(".rlib") {
            return Some(path);
        }
        rest = rest.strip_prefix(',').unwrap_or("");
    }
    None
}

fn parse_json_string(input: &mut &str) -> Option<String> {
    let s = input.strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = s.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => {
                *input = chars.as_str();
                return Some(out);
            }
            '\\' => match chars.next()? {
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                '/' => out.push('/'),
                other => out.push(other),
            },
            other => out.push(other),
        }
    }
    None
}

fn check_ui_file(
    env: &CompilerEnv,
    out_dir: &Path,
    crate_name: &str,
    relative_path: &str,
) -> Result<Output, std::io::Error> {
    let mut cmd = Command::new(&env.rustc);
    cmd.current_dir(env!("CARGO_MANIFEST_DIR"))
        .args([
            "--crate-type=bin",
            "--edition=2024",
            "--emit=metadata",
            "--cap-lints=allow",
            "--color=never",
            "--crate-name",
            crate_name,
        ])
        .arg("--out-dir")
        .arg(out_dir)
        .arg("-L")
        .arg(format!("dependency={}", env.deps_dir.display()));
    for (name, path) in &env.externs {
        cmd.arg("--extern")
            .arg(format!("{name}={}", path.display()));
    }
    cmd.arg(relative_path).output()
}

#[test]
fn leases_and_admissions_offer_no_way_around_their_seals() -> TestResult {
    let compiler = resolve_compiler_env()?;
    let out_dir = TempDir::new()?;

    let (control, results) = thread::scope(|scope| {
        let control = scope.spawn(|| {
            check_ui_file(
                &compiler,
                &out_dir.0,
                "ui_sealed_surface_valid",
                "tests/suite/ui/sealed_surface_valid.rs",
            )
        });
        let handles: Vec<_> = COMPILE_FAIL_CASES
            .iter()
            .map(|case| {
                (
                    case,
                    scope
                        .spawn(|| check_ui_file(&compiler, &out_dir.0, case.crate_name, case.path)),
                )
            })
            .collect();

        let control = control.join();
        let results: Vec<_> = handles
            .into_iter()
            .map(|(case, handle)| (case, handle.join()))
            .collect();
        (control, results)
    });

    let control_output = control.map_err(|_| "positive control worker panicked")??;
    assert!(
        control_output.status.success(),
        "positive control failed to check:\n{}",
        String::from_utf8_lossy(&control_output.stderr)
    );

    for (case, joined) in results {
        let output = joined.map_err(|_| "compile-fail worker panicked")??;
        assert_compile_fail(case, &output);
    }
    Ok(())
}

fn assert_compile_fail(case: &CompileFailCase, output: &Output) {
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success(),
        "`{}` unexpectedly compiled without error",
        case.path
    );
    for forbidden in ["error[E0460]", "error[E0463]", "error[E0465]"] {
        assert!(
            !stderr.contains(forbidden),
            "`{}` failed with crate-wiring error `{forbidden}`:\n{stderr}",
            case.path
        );
    }
    for snippet in case.expected_snippets {
        assert!(
            stderr.contains(snippet),
            "`{}` stderr missing expected diagnostic `{snippet}`:\n{stderr}",
            case.path
        );
    }
}
