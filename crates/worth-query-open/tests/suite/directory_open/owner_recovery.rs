//! Cut the creating process inside open, on each side of the durable
//! incarnation. A protected MAIN makes attachment read the clock again
//! after the genesis sync, before the caller receives the Home.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use worth_query_decl::{worth_program, BranchAuthorization, RebacPolicy, Timestamp, WorthBranch};
use worth_query_open::{Clock, ManualClock};
use worth_value::MonotonicInstant;

use super::super::fixture::{Docs, FiledIn, Folder};
use super::initial_owner::{check_grants, grants};
use super::{
    clock, config, fs, image, in_directory, CreateOnly, CursorKey, Doc, DriveEdit, ExistingOnly,
    Home, HomeConfig, Path, PrincipalStatus, Run, HOME,
};

#[derive(WorthBranch)]
#[worth(name = "main", forbid_delete)]
pub struct Main;

worth_program! {
    pub struct ProtectedDrive;
    name: "drive.protected",



    declare: [Main, Folder, Doc, Docs, DriveEdit, FiledIn],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

struct Cut {
    clock: Arc<ManualClock>,
    remaining: AtomicUsize,
}

impl Clock for Cut {
    fn monotonic(&self) -> MonotonicInstant {
        self.clock.monotonic()
    }

    fn wall(&self) -> Result<Timestamp, worth_value::Error> {
        if self.remaining.fetch_sub(1, Ordering::SeqCst) == 0 {
            std::process::exit(47);
        }
        self.clock.wall()
    }
}

fn observe(op: &str, home: Option<&Home<ProtectedDrive>>) -> String {
    let accepted = home.is_some();
    let (owner, active, scope, branch) = if let Some(home) = home {
        home.govern_read(|tx| {
            let id = tx.principal_id(b"owner");
            let status = tx.principal_status(id)?;
            let rival = tx.principal_status(tx.principal_id(b"rival"))?;
            let owner = if rival != PrincipalStatus::Unknown {
                2
            } else {
                u8::from(status != PrincipalStatus::Unknown)
            };
            let [scope, branch] = grants().map(|(target, rights)| {
                let rows = tx.list_grants(target).unwrap();
                matches!(rows.as_slice(), [g] if g.subject() == id && g.rights() == rights)
            });
            Ok::<_, worth_query_host::Error>((
                owner,
                status == PrincipalStatus::Active,
                scope,
                branch,
            ))
        })
        .unwrap()
    } else {
        (0, false, false, false)
    };
    format!(
        r#"    {{ "op": "{op}", "accepted": {accepted}, "owner": {owner}, "active": {active}, "scope": {scope}, "branch": {branch} }}"#
    )
}

fn recovered(path: &Path) {
    let reopen = || {
        worth_query_open::HomeBuilder::<ProtectedDrive>::directory(path, ExistingOnly, config(HOME))
            .open()
            .unwrap()
    };
    let mut states = vec![observe("start", None), observe("lost", None)];
    let before = image(path);
    let rival =
        worth_query_open::HomeBuilder::<ProtectedDrive>::directory(path, CreateOnly, config(HOME))
            .initial_owner(b"rival", grants())
            .open();
    assert_eq!(rival.err().unwrap().spec().code, "STORE_DIRECTORY_OCCUPIED");
    assert_eq!(before, image(path));
    states.push(observe("rival", None));
    let (home, report) = reopen();
    assert_eq!((report.replayed, report.incarnation), (1, 2));
    states.push(observe("reopen", Some(&home)));
    let owner = worth_query_ops::OpsHome::new(&home)
        .governance()
        .find_principal(b"owner")
        .unwrap()
        .0;
    check_grants(&home, owner);
    home.session(owner)
        .unwrap()
        .act(Run::fresh(DriveEdit {
            batch: crate::suite::fixture::DriveOps {
                ops: vec![crate::suite::fixture::DriveOp::InsertDoc {
                    scope: None,
                    size: 9,
                }],
            },
        }))
        .unwrap()
        .executed()
        .unwrap();
    let [(scope, _), _] = grants();
    home.govern(|tx| {
        let id = tx.list_grants(scope)?[0].id();
        tx.revoke(scope, id)
    })
    .map(|(answer, _)| answer)
    .unwrap();
    states.push(observe("revoke", Some(&home)));
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    states.push(observe("checkpoint", Some(&home)));
    drop(home);
    let (home, report) = reopen();
    assert!(report.from_checkpoint);
    states.push(observe("reopen", Some(&home)));
    worth_query_ops::OpsHome::new(&home)
        .governance()
        .deactivate_principal(owner)
        .unwrap();
    states.push(observe("suspend", Some(&home)));
    drop(home);
    states.push(observe("reopen", Some(&reopen().0)));
    check_trace(&states);
}

fn check_trace(states: &[String]) {
    let trace = format!("{{\n  \"#meta\": {{ \"format\": \"ITF\" }},\n  \"vars\": [\"op\", \"accepted\", \"owner\", \"active\", \"scope\", \"branch\"],\n  \"states\": [\n{}\n  ]\n}}\n", states.join(",\n"));
    if let Some(dir) = std::env::var_os("WORTH_DST_TRACE_DIR") {
        fs::create_dir_all(&dir).unwrap();
        fs::write(Path::new(&dir).join("initial_owner.itf.json"), &trace).unwrap();
    }
    if std::env::var_os("WORTH_BLESS_TRACES").is_some() {
        fs::write(
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../proofs/quint/relational/initial_owner.itf.json"
            ),
            trace,
        )
        .unwrap();
    } else {
        assert_eq!(
            trace,
            include_str!("../../../../../proofs/quint/relational/initial_owner.itf.json")
        );
    }
}

#[test]
fn interruptions_inside_open_preserve_only_complete_enrollment() {
    const CHILD: &str = "WORTH_OWNER_CUT";
    if let Some(path) = std::env::var_os(CHILD) {
        let remaining =
            AtomicUsize::new(std::env::var("WORTH_OWNER_READ").unwrap().parse().unwrap());
        let clock = Arc::new(Cut {
            clock: clock(),
            remaining,
        });
        let config = HomeConfig::new(HOME, clock, CursorKey::new([7; 32]));
        let _opened =
            worth_query_open::HomeBuilder::<ProtectedDrive>::directory(path, CreateOnly, config)
                .initial_owner(b"owner", grants())
                .open()
                .unwrap();
        panic!("open returned before the cut");
    }
    for cut in [0, 1] {
        in_directory(&format!("owner-cut-{cut}"), |path| {
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "suite::directory_open::owner_recovery::interruptions_inside_open_preserve_only_complete_enrollment"])
                .env(CHILD, path).env("WORTH_OWNER_READ", cut.to_string()).status().unwrap();
            assert_eq!(status.code(), Some(47));
            if cut == 1 {
                recovered(path);
            } else {
                let before = image(path);
                assert!(path.join("manifest").exists());
                for (mode, code) in [
                    (ExistingOnly, "STORE_NOT_FOUND"),
                    (CreateOnly, "STORE_DIRECTORY_OCCUPIED"),
                ] {
                    let err = worth_query_open::HomeBuilder::<ProtectedDrive>::directory(
                        path,
                        mode,
                        config(HOME),
                    )
                    .open()
                    .err()
                    .unwrap();
                    assert_eq!(err.spec().code, code);
                    assert_eq!(image(path), before);
                }
            }
        });
    }
}

#[test]
fn protected_main_opens_read_only_and_survives_isolated_restore_and_reopen() {
    use worth_query_decl::Ability;
    use worth_query_host::{GrantTarget, HomeId, MAIN};
    use worth_query_open::RecoveryLimits;
    use worth_query_ops::{ArchivePlan, BackupArchive, BackupRequest};
    in_directory("protected-recovery", |path| {
        let (home, _) = worth_query_open::HomeBuilder::<ProtectedDrive>::directory(
            path,
            CreateOnly,
            config(HOME),
        )
        .initial_owner(b"owner", grants())
        .open()
        .unwrap();
        let before = image(path);
        drop(
            worth_query_open::HomeBuilder::<ProtectedDrive>::directory(
                path,
                worth_query_open::DirectoryMode::ExistingOnly,
                config(HOME),
            )
            .open_read_only()
            .unwrap(),
        );
        assert_eq!(before, image(path));
        let request = BackupRequest {
            attempt: [2; 32],
            deployment: [3; 32],
            limits: RecoveryLimits::default(),
        };
        let mut archive = BackupArchive::create(path.with_extension("backup")).unwrap();
        let storage = &home;
        let plan = ArchivePlan {
            archive_id: [12; 32],
            request,
            hold_bytes_cap: 1 << 24,
            max_frames_per_range: 4,
        };
        let base = worth_query_ops::OpsHome::new(storage)
            .start_archive(&mut archive, plan)
            .unwrap();
        worth_query_ops::OpsHome::new(storage)
            .activate_archive(&base)
            .unwrap();
        home.govern(|tx| tx.set_principal(b"later", true)).unwrap();
        let tip = worth_query_ops::OpsHome::new(storage)
            .archive_step(&mut archive, 4)
            .unwrap()
            .acknowledged
            .unwrap();
        let chain = archive.coverage(tip, request.limits).unwrap();
        for (suffix, id) in [("base", 72), ("prefix", 73)] {
            let child = path.with_extension(suffix);
            let builder = |mode| {
                worth_query_open::HomeBuilder::<ProtectedDrive>::directory(
                    &child,
                    mode,
                    config(HomeId::from_bytes([id; 16])),
                )
            };
            let restore = builder(CreateOnly).recovery_source(
                worth_query_open::RecoveryOptions::new(HOME, request.deployment),
            );
            let (restored, report) = if suffix == "base" {
                restore
                    .restore_isolated(archive.verify(base.id, request.limits).unwrap())
                    .unwrap()
            } else {
                let end = chain.at_lsn(tip.through()).unwrap();
                restore.restore_through(chain.select(end).unwrap()).unwrap()
            };
            assert_eq!(
                report.point().lsn(),
                if suffix == "base" {
                    base.cut.through
                } else {
                    tip.through()
                }
            );
            let owner = worth_query_ops::OpsHome::new(&home)
                .governance()
                .find_principal(b"owner")
                .unwrap()
                .0;
            let target = GrantTarget::Branch(MAIN);
            super::read_only::unchanged(&child, || {
                assert!(restored.can(owner, MAIN, Ability::Fork, target).unwrap());
                assert!(!restored.can(owner, MAIN, Ability::Delete, target).unwrap());
            });
            restored.close().unwrap();
            let reopened = builder(ExistingOnly)
                .recovery_source(worth_query_open::RecoveryOptions::new(
                    HOME,
                    request.deployment,
                ))
                .open_isolated()
                .unwrap();
            reopened.close().unwrap();
        }
    });
}
