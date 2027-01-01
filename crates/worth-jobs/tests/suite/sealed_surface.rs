//! Compile-fence checks for `worth-jobs`'s sealed types (`JobLeaseToken`,
//! admission typing, blob custody, verified sections and `PluginSession`).
//!
//! Runs `rustc --emit=metadata` directly against the already-built `.rlib`
//! artifacts in this test binary's `deps/` directory instead of spawning a
//! nested `cargo` / `trybuild` build of `aws-lc-sys` and transitive crates.
use std::collections::BTreeMap;
use std::env;
use std::error::Error as StdError;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::thread;
use std::time::SystemTime;

type TestResult<T = ()> = Result<T, Box<dyn StdError>>;

const POSITIVE_CONTROL: &str = "tests/suite/ui/sealed_surface_valid.rs";

struct CompileFailCase {
    crate_name: &'static str,
    path: &'static str,
    expected_snippets: &'static [&'static str],
}

const COMPILE_FAIL_CASES: [CompileFailCase; 12] = [
    CompileFailCase {
        crate_name: "ui_pure_dispatch",
        path: "tests/suite/ui/pure_dispatch.rs",
        expected_snippets: &[
            "action `RequestRender` dispatches external work through writes(Answer)",
            "Remove `effect = pure`",
        ],
    },
    CompileFailCase {
        crate_name: "ui_invalid_family",
        path: "tests/suite/ui/invalid_family.rs",
        expected_snippets: &[
            "Artifact: FamilyAnswer",
            "duplicate part key",
            "packed v1 key requires",
            "no field `m`",
            "a part requires one EntityRef",
            "a part requires one #[worth(payload)]",
            "part_of supplies the sole owner and its disclosure",
        ],
    },
    CompileFailCase {
        crate_name: "ui_bypass_family",
        path: "tests/suite/ui/bypass_family.rs",
        expected_snippets: &[
            "add the highlighted `Page` field to `writes(...)` on `valid::Ask`",
            "`Packed<JobAnswered>: worth_query_decl::__macro::Unpacked` is not satisfied",
            "action `valid::Ask` does not declare that it writes `Page`",
            "cannot find function, tuple struct or tuple variant `JobAnswered`",
            "ByJob<JobAnswered>>: worth_query_decl::__macro::Unpacked` is not satisfied",
        ],
    },
    CompileFailCase {
        crate_name: "ui_unanswerable_jobs",
        path: "tests/suite/ui/unanswerable_jobs.rs",
        expected_snippets: &[
            "<Artifact as WorthEntity>::Origin == AnswerOrigin",
            "expected `JobAnswered`, found `Person`",
        ],
    },
    CompileFailCase {
        crate_name: "ui_undeclared_dispatch",
        path: "tests/suite/ui/undeclared_dispatch.rs",
        expected_snippets: &[
            "`Desk` does not declare `JobDispatch<Stray>`",
            "expected `&u64`, found `&Pages`",
        ],
    },
    CompileFailCase {
        crate_name: "ui_native_answer",
        path: "tests/suite/ui/native_answer.rs",
        expected_snippets: &[
            "expected `Person`, found `JobAnswered`",
            "action `Attach` does not declare that it writes `valid::Approval`",
        ],
    },
    CompileFailCase {
        crate_name: "ui_unseen_status",
        path: "tests/suite/ui/unseen_status.rs",
        expected_snippets: &["argument #1 of type `&Session<Desk>` is missing"],
    },
    CompileFailCase {
        crate_name: "ui_unverified_sections",
        path: "tests/suite/ui/unverified_sections.rs",
        expected_snippets: &[
            "error[E0599]: no method named `sections`",
            "expected `VerifiedPluginManifest`, found `PluginManifest`",
        ],
    },
    CompileFailCase {
        crate_name: "ui_unleased_blob",
        path: "tests/suite/ui/unleased_blob.rs",
        expected_snippets: &["expected `StagedBlobId`, found `JobBlob`"],
    },
    CompileFailCase {
        crate_name: "ui_forged_token",
        path: "tests/suite/ui/forged_token.rs",
        expected_snippets: &[
            "cannot construct `JobLeaseToken` with struct literal syntax due to private fields",
            "private field",
            "`issuer`, `epoch`, `agent`, `purpose`, `kind` and `expires_at`",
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
        crate_name: "ui_plugin_session_escape",
        path: "tests/suite/ui/plugin_session_escape.rs",
        expected_snippets: &[
            "error[E0599]: no method named `set_member` found for reference `&PluginSession<P>`",
            "error[E0599]: no method named `reclaim_pages` found for reference `&PluginSession<P>`",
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

fn rlib_candidates(deps_dir: &Path, crate_name: &str) -> TestResult<Vec<PathBuf>> {
    let prefix = format!("lib{crate_name}-");
    let mut found: Vec<(SystemTime, PathBuf)> = Vec::new();
    for entry in fs::read_dir(deps_dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(text) = name.to_str() else {
            continue;
        };
        if text.starts_with(&prefix) && text.ends_with(".rlib") {
            let modified = entry
                .metadata()?
                .modified()
                .unwrap_or(SystemTime::UNIX_EPOCH);
            found.push((modified, entry.path()));
        }
    }
    found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    assert!(
        !found.is_empty(),
        "no compiled `.rlib` found for `{crate_name}` in `{}`",
        deps_dir.display()
    );
    Ok(found.into_iter().map(|(_, path)| path).collect())
}

fn build_candidate(
    rustc: &OsString,
    deps_dir: &Path,
    jobs: &Path,
    decl: &Path,
    host: &Path,
) -> CompilerEnv {
    let mut externs = BTreeMap::new();
    externs.insert("worth_jobs", jobs.to_path_buf());
    externs.insert("worth_query_decl", decl.to_path_buf());
    externs.insert("worth_query_host", host.to_path_buf());
    CompilerEnv {
        rustc: rustc.clone(),
        deps_dir: deps_dir.to_path_buf(),
        externs,
    }
}

fn resolve_compiler_env(out_dir: &Path) -> TestResult<CompilerEnv> {
    let exe = env::current_exe()?;
    let deps_dir = exe
        .parent()
        .ok_or("test binary has no parent deps directory")?
        .to_path_buf();
    let rustc = env::var_os("RUSTC").unwrap_or_else(|| OsString::from("rustc"));

    let jobs_rlibs = rlib_candidates(&deps_dir, "worth_jobs")?;
    let decl_rlibs = rlib_candidates(&deps_dir, "worth_query_decl")?;
    let host_rlibs = rlib_candidates(&deps_dir, "worth_query_host")?;

    let mut last_err = String::new();
    for jobs in &jobs_rlibs {
        let mut all_svh_mismatch = true;
        let mut pair_failures = Vec::new();
        for host in &host_rlibs {
            for decl in &decl_rlibs {
                let candidate = build_candidate(&rustc, &deps_dir, jobs, decl, host);
                let output = check_ui_file(
                    &candidate,
                    out_dir,
                    "ui_sealed_surface_valid",
                    POSITIVE_CONTROL,
                )?;
                if output.status.success() {
                    return Ok(candidate);
                }
                let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
                let is_svh_mismatch =
                    stderr.contains("error[E0460]") || stderr.contains("error[E0514]");
                if !is_svh_mismatch {
                    all_svh_mismatch = false;
                }
                pair_failures.push(format!(
                    "--- jobs={}, host={}, decl={} ---\n{stderr}",
                    jobs.display(),
                    host.display(),
                    decl.display()
                ));
            }
        }
        let joined = pair_failures.join("\n");
        assert!(
            all_svh_mismatch,
            "positive control `{POSITIVE_CONTROL}` failed across all `(worth_query_host, worth_query_decl)` pairs for `{}`:\n{joined}",
            jobs.display()
        );
        last_err = joined;
    }

    Err(format!(
        "no ABI-compatible `(worth_jobs, worth_query_decl, worth_query_host)` rlib triple in `{}`:\n{last_err}",
        deps_dir.display()
    )
    .into())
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
            "--verbose",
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
    let out_dir = TempDir::new()?;
    let compiler = resolve_compiler_env(&out_dir.0)?;

    let results = thread::scope(|scope| {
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

        handles
            .into_iter()
            .map(|(case, handle)| (case, handle.join()))
            .collect::<Vec<_>>()
    });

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
    for forbidden in [
        "error[E0460]",
        "error[E0463]",
        "error[E0464]",
        "error[E0514]",
    ] {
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
