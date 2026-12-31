//! The winning creator gets exactly its requested rights, even if it exits
//! without making an application write. Recovery never repairs an owner.

use crate::suite::fixture::sized;
use worth_query_decl::lowering::WorthEntity;
use worth_query_decl::{
    worth_program, Ability, BoundedString, BranchAuthorization, EntityId, EntityRef, RebacPolicy,
    Rights, WorthEntity,
};
use worth_query_host::{
    Acted, Error, Grant, GrantTarget, HomeId, RefusalKind, Run, SnapshotRead, MAIN,
};
use worth_query_open::{RamDisk, RamMedia, RolloutPosture};

use super::super::causal_inspection::{Detail, Trace};
use super::super::fixture::org::{Employee, Org};
use super::super::fixture::{seen_size, FiledIn, Folder, SeenSize, SCOPE};
use super::{
    config, image, in_directory, open, CreateOnly, Doc, Docs, Drive, DriveEdit, ExistingOnly, Home,
    Path, PrincipalStatus, HOME,
};

pub(super) fn grants() -> [(GrantTarget, Rights); 2] {
    [
        (
            GrantTarget::Scope(SCOPE),
            Rights::of(&[Ability::Read, Ability::Write]),
        ),
        (
            GrantTarget::Branch(MAIN),
            Rights::of(&[Ability::Enter, Ability::Commit, Ability::Fork]),
        ),
    ]
}

pub(super) fn check_grants<P: worth_query_decl::WorthProgram>(home: &Home<P>, owner: EntityId) {
    home.govern_read(|tx| {
        for (target, rights) in grants() {
            let installed = tx.list_grants(target)?;
            assert_eq!(installed.len(), 1);
            assert_eq!(
                installed[0],
                Grant::allow(installed[0].id(), owner, rights, target)
            );
        }
        Ok::<_, Error>(())
    })
    .unwrap();
}

fn edit(home: &Home<Drive>, owner: EntityId) -> Result<(), Error> {
    home.session(owner)?
        .act(Run::fresh(crate::suite::fixture::InsertDoc { size: 17 }))
        .and_then(Acted::executed)
        .map(drop)
}

#[test]
fn creator_exit_before_first_action_preserves_authority() {
    const CHILD: &str = "WORTH_OWNER_EXIT";
    if let Some(path) = std::env::var_os(CHILD) {
        let (_home, report) = sized(worth_query_open::HomeBuilder::<Drive>::directory(
            path,
            CreateOnly,
            config(HOME),
        ))
        .initial_owner(b"owner", grants().into_iter().rev())
        .open()
        .unwrap();
        assert!(report.created);
        std::process::exit(43);
    }
    in_directory("owner-exit", |path| {
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "suite::directory_open::initial_owner::creator_exit_before_first_action_preserves_authority"])
            .env(CHILD, path).status().unwrap();
        assert_eq!(status.code(), Some(43));
        let (home, report) = open(path, ExistingOnly, HOME).unwrap();
        assert_eq!((report.replayed, report.incarnation), (1, 2));
        let (owner, status) = worth_query_ops::OpsHome::new(&home)
            .governance()
            .find_principal(b"owner")
            .unwrap();
        assert_eq!(status, PrincipalStatus::Active);
        check_grants(&home, owner);
        edit(&home, owner).unwrap();
        let session = home.session(owner).unwrap();
        let branch = session.branches().create("work").unwrap();
        session.branches().switch(branch).unwrap();
        assert_eq!(session.pin().unwrap().query(Docs).unwrap().rows().len(), 1);
        session
            .act(Run::fresh(crate::suite::fixture::InsertDoc { size: 23 }))
            .unwrap()
            .executed()
            .unwrap();
        assert_eq!(session.pin().unwrap().query(Docs).unwrap().rows().len(), 2);
    });
}

#[test]
fn invalid_enrollment_is_refused_before_touching_media() {
    in_directory("owner-invalid", |path| {
        let create = || {
            sized(worth_query_open::HomeBuilder::<Drive>::directory(
                path,
                CreateOnly,
                config(HOME),
            ))
        };
        let [row, branch] = grants();
        for builder in [
            create().initial_owner(b"", grants()),
            create().initial_owner(b"a", []),
            create().initial_owner(b"a", [row, (row.0, branch.1)]),
            create().initial_owner(b"a", [(row.0, Rights::NONE)]),
            create()
                .initial_owner(b"a", [row])
                .initial_owner(b"b", [branch]),
            sized(worth_query_open::HomeBuilder::<Drive>::directory(
                path,
                ExistingOnly,
                config(HOME),
            ))
            .initial_owner(b"a", grants()),
            sized(worth_query_open::HomeBuilder::<Drive>::new(
                RamMedia::new(&RamDisk::new()),
                config(HOME),
            ))
            .initial_owner(b"a", grants()),
        ] {
            assert!(matches!(
                builder.open(),
                Err(ref __e) if __e.code() == "HOST_UNSUPPORTED"
            ));
            assert!(!path.exists());
        }
        let child = EntityId::new(Detail::ENTITY.table(), 1, 0);
        let invalid =
            worth_query_open::HomeBuilder::<Trace>::directory(path, CreateOnly, config(HOME))
                .initial_owner(b"a", [row, (GrantTarget::Entity(child), row.1)])
                .open()
                .err()
                .unwrap();
        assert_eq!(invalid.spec().code, "REL_CO_DISCLOSED_GRANT");
        assert!(!path.exists());
    });
}

#[test]
fn only_explicit_targets_open_and_principals_use_the_declared_table() {
    in_directory("owner-table", |path| {
        let [_, branch] = grants();
        let mut key = *b"ada";
        let builder =
            worth_query_open::HomeBuilder::<Org>::directory(path, CreateOnly, config(HOME))
                .provide(super::super::fixture::org::OrgHooks::default())
                .initial_owner(&key, [branch]);
        key[0] = b'e';
        let (home, _) = builder.open().unwrap();
        assert_eq!(
            worth_query_ops::OpsHome::new(&home)
                .governance()
                .find_principal(&key)
                .unwrap()
                .1,
            PrincipalStatus::Unknown
        );
        let (ada, standing) = worth_query_ops::OpsHome::new(&home)
            .governance()
            .find_principal(b"ada")
            .unwrap();
        assert_eq!(standing, PrincipalStatus::Active);
        assert_eq!(ada.table(), Employee::ENTITY.table());
        assert_eq!(
            home.govern(|tx| tx.set_principal(b"ada", true)).unwrap().0,
            ada
        );
    });
    in_directory("owner-limited", |path| {
        let [_, branch] = grants();
        let (home, _) = sized(worth_query_open::HomeBuilder::<Drive>::directory(
            path,
            CreateOnly,
            config(HOME),
        ))
        .initial_owner(b"owner", [branch])
        .open()
        .unwrap();
        let owner = worth_query_ops::OpsHome::new(&home)
            .governance()
            .find_principal(b"owner")
            .unwrap()
            .0;
        home.session(owner).unwrap();
        assert_eq!(edit(&home, owner).unwrap_err().kind(), RefusalKind::Authz);
    });
}

fn no_repair(path: &Path, suspend: bool) {
    let (home, _) = sized(worth_query_open::HomeBuilder::<Drive>::directory(
        path,
        CreateOnly,
        config(HOME),
    ))
    .initial_owner(b"owner", grants())
    .open()
    .unwrap();
    let governance = worth_query_ops::OpsHome::new(&home).governance();
    let owner = governance.find_principal(b"owner").unwrap().0;
    edit(&home, owner).unwrap();
    let scope = GrantTarget::Scope(SCOPE);
    if suspend {
        governance.deactivate_principal(owner).unwrap();
    } else {
        home.govern(|tx| {
            let id = tx.list_grants(scope)?[0].id();
            tx.revoke(scope, id)
        })
        .map(|(answer, _)| answer)
        .unwrap();
    }
    let verify = |home: &Home<Drive>| {
        let gov = worth_query_ops::OpsHome::new(home).governance();
        let standing = if suspend {
            PrincipalStatus::Suspended
        } else {
            PrincipalStatus::Active
        };
        assert_eq!(gov.find_principal(b"owner").unwrap(), (owner, standing));
        assert_eq!(
            home.govern_read(|tx| tx.list_grants(scope)).unwrap().len(),
            usize::from(suspend)
        );
        assert_eq!(edit(home, owner).unwrap_err().kind(), RefusalKind::Authz);
    };
    let disk = RamDisk::new();
    let fork = config(HomeId::from_bytes([19; 16]));
    let (copy, _) = worth_query_ops::OpsHome::new(&home)
        .environment_fork(RamMedia::new(&disk), fork.clone())
        .unwrap();
    verify(&copy);
    drop(copy);
    verify(
        &sized(worth_query_open::HomeBuilder::<Drive>::new(
            RamMedia::new(&disk),
            fork,
        ))
        .open()
        .unwrap()
        .0,
    );
    drop(home);
    for checkpoint in [false, true] {
        let before = image(path);
        let attempt = sized(worth_query_open::HomeBuilder::<Drive>::directory(
            path,
            ExistingOnly,
            config(HOME),
        ))
        .initial_owner(b"owner", grants())
        .open();
        assert!(matches!(
            attempt,
            Err(ref __e) if __e.code() == "HOST_UNSUPPORTED"
        ));
        assert_eq!(image(path), before);
        let (reopened, report) = open(path, ExistingOnly, HOME).unwrap();
        assert_eq!(report.from_checkpoint, checkpoint);
        verify(&reopened);
        worth_query_ops::OpsHome::new(&reopened)
            .checkpoint()
            .unwrap();
    }
}

#[test]
fn reopen_and_environment_fork_preserve_revocation_and_suspension() {
    in_directory("owner-revoke", |path| no_repair(path, false));
    in_directory("owner-suspend", |path| no_repair(path, true));
}

#[derive(WorthEntity)]
#[worth(name = "drive.member", principal)]
struct Member {
    pub badge: BoundedString<16>,
}

worth_program! {
    struct DriveWithMember;
    name: "drive.core",
    version: 2,



    declare: [Folder, Doc, Member, DriveEdit, Docs, SeenSize, FiledIn],
    authorization: BranchAuthorization::all_from(
        RebacPolicy::new().inherit_through::<FiledIn>()
    ),
}

#[derive(WorthEntity)]
#[worth(name = "rollout.cabinet")]
struct Cabinet {
    pub label: BoundedString<16>,
}

#[derive(WorthEntity)]
#[worth(name = "rollout.note")]
struct NoteBeforeClass {
    #[worth(weak_ref = "cabinet of origin before class adoption")]
    pub cabinet: EntityRef<Cabinet>,
}

#[derive(WorthEntity)]
#[worth(name = "rollout.note", disclosed_with = Cabinet)]
struct NoteAfterClass {
    pub cabinet: EntityRef<Cabinet>,
}

worth_program! {
    struct RolloutBeforeClass;
    name: "rollout.owner_class",
    version: 1,


    declare: [Cabinet, NoteBeforeClass],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

worth_program! {
    struct RolloutAfterClass;
    name: "rollout.owner_class",
    version: 2,


    declare: [Cabinet, NoteAfterClass],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn reopen_before_checkpoint_survives_adding_a_principal_entity() {
    in_directory("owner-add-principal", |path| {
        let (created, _) = sized(worth_query_open::HomeBuilder::<Drive>::directory(
            path,
            CreateOnly,
            config(HOME),
        ))
        .initial_owner(b"owner", grants())
        .open()
        .unwrap();
        let (owner, status) = worth_query_ops::OpsHome::new(&created)
            .governance()
            .find_principal(b"owner")
            .unwrap();
        assert_eq!(status, PrincipalStatus::Active);
        drop(created);

        let (reopened, report) = worth_query_open::HomeBuilder::<DriveWithMember>::directory(
            path,
            ExistingOnly,
            config(HOME),
        )
        .bind_recipe::<SeenSize>(seen_size)
        .open()
        .unwrap();
        assert!(!report.from_checkpoint);
        assert_eq!(report.replayed, 1);
        check_grants(&reopened, owner);
        reopened
            .session(owner)
            .unwrap()
            .act(Run::fresh(DriveEdit {
                batch: crate::suite::fixture::DriveOps {
                    ops: vec![crate::suite::fixture::DriveOp::InsertDoc {
                        scope: None,
                        size: 31,
                    }],
                },
            }))
            .unwrap()
            .executed()
            .unwrap();
    });
}

pub(super) fn read_then_edit(path: &Path, expected: i64) -> (String, String) {
    let (home, report) = open(path, ExistingOnly, HOME).unwrap();
    assert!(report.from_checkpoint);
    let lookup = |name: &[u8]| {
        let (who, status) = worth_query_ops::OpsHome::new(&home)
            .governance()
            .find_principal(name)
            .unwrap();
        assert_eq!(status, PrincipalStatus::Active);
        who
    };
    let owner = lookup(b"owner");
    let guest = lookup(b"guest");
    let sizes = |home: &Home<Drive>, who| {
        home.session(who)
            .unwrap()
            .pin()
            .unwrap()
            .query(Docs)
            .unwrap()
            .rows()
            .iter()
            .map(|row| row.value(Doc::SIZE).unwrap().present().unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(sizes(&home, owner), [expected]);
    assert!(sizes(&home, guest).is_empty());
    let denied = edit(&home, guest).unwrap_err();
    assert_eq!(denied.kind(), RefusalKind::Authz);
    edit(&home, owner).unwrap();
    drop(home);
    let (home, _) = open(path, ExistingOnly, HOME).unwrap();
    assert_eq!(sizes(&home, owner), [17, expected]);
    (format!("{denied:?}"), denied.to_string())
}

mod revocation;
