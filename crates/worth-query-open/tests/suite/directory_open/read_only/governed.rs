use super::{
    config, create, grant, in_directory, initial_owner, open, reader, unchanged, Acted, CreateOnly,
    Doc, Drive, DriveEdit, EntityId, Error, ExistingOnly, GrantTarget, IsolatedHome, Run, HOME,
};
use crate::suite::fixture::{OWNER, SCOPE};
use worth_query_decl::{worth_program, BranchAuthorization, RebacPolicy, Value, WorthRecord};
use worth_query_host::{BranchId, BranchIntent, KeyProvider, PrincipalStatus, Side, MAIN};
use worth_query_open::LocalKmsProvider;
#[derive(WorthRecord)]
#[worth(name = "workspace.creator", key(slot))]
pub struct Creator {
    pub slot: i64,
    pub principal: worth_query_decl::InlineBytes<16>,
}

worth_program! {
    pub struct Workspace;
    name: "workspace.core",
    version: 1,
    entities: [Doc],
    records: [Creator],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn trusted_reader_discovers_the_creator_without_the_creation_key() {
    in_directory("creator", |path| {
        let (home, owner) = {
            let mut key = [0; 32];
            LocalKmsProvider::from_master_key([9; 32])
                .fill_random(&mut key)
                .unwrap();
            let (home, _) = worth_query_open::HomeBuilder::<Workspace>::directory(
                path,
                CreateOnly,
                config(HOME),
            )
            .initial_owner(&key, initial_owner::grants())
            .open()
            .unwrap();
            let owner = worth_query_ops::OpsHome::new(&home)
                .governance()
                .find_principal(&key)
                .unwrap()
                .0;
            (home, owner)
        };
        home.govern(|g| {
            g.put_record(Creator {
                slot: 1,
                principal: worth_query_decl::InlineBytes::new(owner.to_le_bytes()).unwrap(),
            })
        })
        .map(|(answer, _)| answer)
        .unwrap();
        let discover = |snapshot: &IsolatedHome<Workspace>| {
            let row = snapshot
                .govern_read(|g| g.record::<Creator>(&[Value::Int(1)]))
                .unwrap()
                .unwrap();
            let found = EntityId::from_le_bytes(row.principal.as_bytes().try_into().unwrap());
            assert_eq!(found, owner);
            assert_eq!(snapshot.inspect(found).unwrap().principal(), owner);
        };
        let snapshot = worth_query_open::HomeBuilder::<Workspace>::directory(
            path,
            worth_query_open::DirectoryMode::ExistingOnly,
            config(HOME),
        )
        .open_read_only()
        .unwrap();
        unchanged(path, || {
            assert_eq!(
                open(path, ExistingOnly, HOME).err().unwrap().spec().code,
                "STORE_WRITER_LOCKED"
            );
            discover(&snapshot);
        });
        // Complete a writer commit and checkpoint inside the read attempt.
        // The selected root must remain fixed even as the directory advances.
        snapshot
            .govern_read(|g| {
                let later = g.principal_id(b"later");
                assert_eq!(g.principal_status(later)?, PrincipalStatus::Unknown);
                std::thread::scope(|scope| {
                    scope.spawn(|| {
                        home.govern(|tx| tx.set_principal(b"later", true)).unwrap();
                        worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
                    });
                });
                assert_eq!(g.principal_status(later)?, PrincipalStatus::Unknown);
                let creator = g.record::<Creator>(&[Value::Int(1)])?.unwrap();
                assert_eq!(creator.principal.as_bytes(), owner.to_le_bytes());
                Ok::<_, Error>(())
            })
            .unwrap();
        unchanged(path, || {
            discover(&snapshot);
            let fresh = worth_query_open::HomeBuilder::<Workspace>::directory(
                path,
                worth_query_open::DirectoryMode::ExistingOnly,
                config(HOME),
            )
            .open_read_only()
            .unwrap();
            discover(&fresh);
            assert_eq!(
                fresh
                    .govern_read(|g| g.principal_status(g.principal_id(b"later")))
                    .unwrap(),
                PrincipalStatus::Active
            );
            snapshot.close().unwrap();
        });
    });
}

#[test]
fn history_and_saved_choices_follow_the_selected_branch_without_main_access() {
    in_directory("saved-choices", |path| {
        let (home, owner) = create(path);
        grant(&home, ("reviewer", owner), OWNER, GrantTarget::Branch(MAIN));
        let writer = home.session(owner).unwrap();
        let (doc, _) = writer
            .act(Run::fresh(owner, DriveEdit {}), |d, _| {
                d.insert(Doc { size: 1 })
            })
            .and_then(Acted::executed)
            .unwrap();
        let work = writer.branches().create("work").unwrap();
        let peer = writer.branches().create("peer").unwrap();
        for (branch, size) in [(MAIN, 2), (work, 3), (peer, 4)] {
            writer.branches().switch(branch).unwrap();
            writer
                .act(Run::fresh(doc, DriveEdit {}), |d, _| {
                    d.set(doc, Doc::SIZE, size)
                })
                .and_then(Acted::executed)
                .unwrap();
        }
        let guest = home
            .govern(|tx| tx.set_principal(b"guest", true))
            .unwrap()
            .0;
        grant(&home, ("scope", guest), OWNER, GrantTarget::Scope(SCOPE));
        grant(&home, ("work", guest), OWNER, GrantTarget::Branch(work));
        grant(&home, ("peer", guest), OWNER, GrantTarget::Branch(peer));
        assert!(home.session(guest).unwrap().pin().is_err());
        for (who, target, source) in [(owner, MAIN, work), (guest, work, peer)] {
            let session = home.session(who).unwrap();
            let intent = BranchIntent {
                source_pinned: who == guest,
                ..Default::default()
            };
            let branches = session.branches().governed(intent.clone(), None);
            branches.switch(target).unwrap();
            let review = branches
                .review(worth_query_host::ReviewTarget::Merge(source))
                .unwrap();
            let mut choices = review.clone_merge().unwrap();
            choices
                .resolve(
                    review
                        .conflicts()
                        .iter()
                        .find(|c| matches!(c, worth_query_host::Conflict::Field { .. }))
                        .unwrap(),
                    Side::Source,
                )
                .unwrap();
            let digest = {
                let mut _r = choices.clone_merge().unwrap();
                _r.refresh().unwrap();
                _r
            }
            .digest()
            .unwrap();
            let _ = branches.save_merge_review_choices(&choices).unwrap();
            worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
            unchanged(path, || {
                let snapshot = reader(path);
                let page = snapshot.history(who, target, None, 1).unwrap();
                assert_eq!(page.records()[0].commit(), session.pin().unwrap().commit());
                assert_eq!(
                    snapshot
                        .history(who, target, Some(page.next().unwrap()), 1)
                        .unwrap()
                        .records()[0]
                        .commit(),
                    page.records()[0].parents()[0]
                );
                let outside = snapshot.inspect_branch(who, source).unwrap().commit();
                let end = snapshot.history(who, target, Some(outside), 1).unwrap();
                assert!(end.records().is_empty());
                assert_eq!(end.next(), None);
                let distance = snapshot.branch_divergence(who, target, source).unwrap();
                assert_eq!((distance.ahead, distance.behind), (1, 1));
                let saved = snapshot
                    .inspect_saved_review(who, target, source, &intent)
                    .unwrap()
                    .unwrap();
                assert_eq!(saved.digest().unwrap(), digest);
                assert_eq!(
                    branches
                        .resume_merge_review(source)
                        .unwrap()
                        .unwrap()
                        .digest()
                        .unwrap(),
                    digest
                );
                let mut fresh = intent.clone();
                fresh.extra.require_fresh_auth = true;
                let changed = BranchIntent {
                    source_pinned: !intent.source_pinned,
                    ..intent.clone()
                };
                for wrong in [changed, fresh] {
                    assert!(matches!(
                        snapshot.inspect_saved_review(who, target, source, &wrong),
                        Err(ref __e) if __e.code() == "REL_MERGE_PLAN_CHANGED"));
                }
                assert_eq!(saved.conflicts().len(), 1);
                assert!(snapshot
                    .inspect_saved_review(who, source, target, &intent)
                    .unwrap()
                    .is_none());
                snapshot.close().unwrap();
            });
        }
        let held = reader(path);
        assert!(held
            .inspect_saved_review(owner, work, peer, &BranchIntent::default())
            .unwrap()
            .is_none());
        worth_query_ops::OpsHome::new(&home)
            .governance()
            .deactivate_principal(guest)
            .unwrap();
        unchanged(path, || {
            concealed(&held, guest, work, peer);
            concealed(&reader(path), guest, work, peer);
        });
    });
}

pub(super) fn concealed(
    snapshot: &IsolatedHome<Drive>,
    who: EntityId,
    branch: BranchId,
    other: BranchId,
) {
    let denied = |error: Error| {
        assert!(
            matches!(error, ref e if e.code() == "HOST_RELEASE_UNAVAILABLE"),
            "{error:?}"
        )
    };
    denied(snapshot.inspect_branch(who, branch).err().unwrap());
    denied(snapshot.history(who, branch, None, 1).unwrap_err());
    for (left, right) in [(branch, other), (other, branch)] {
        denied(snapshot.branch_divergence(who, left, right).unwrap_err());
        denied(
            snapshot
                .inspect_saved_review(who, left, right, &BranchIntent::default())
                .unwrap_err(),
        );
    }
}
