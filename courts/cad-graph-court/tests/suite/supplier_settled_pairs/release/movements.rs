//! The protected branch judges the complete destination of each movement.
use super::*;

enum Selection {
    Required(EntityRef<MatePick>),
    Optional(EntityRef<Locator>),
}

struct Scene {
    body: EntityRef<Body>,
    edge: EntityRef<Feature>,
    limit: EntityRef<Feature>,
    selection: Selection,
}

impl Scene {
    fn new(user: &Session<Model>, optional: bool) -> Self {
        let (body, edge, limit) = user.act(Start {}).unwrap();
        let ids = faces(user);
        let pin = user.pin().unwrap();
        let anchor = pin.follow(ids[1]).unwrap();
        let selection = if optional {
            Selection::Optional(
                user.act(Locator::insert(NewLocator {
                    body,
                    anchor: Some(anchor),
                }))
                .unwrap(),
            )
        } else {
            let (_, mate) = user
                .act(Pick {
                    body,
                    edge: pin.follow(ids[0]).unwrap(),
                    limit: anchor,
                })
                .unwrap();
            Selection::Required(mate)
        };
        Self {
            body,
            edge,
            limit,
            selection,
        }
    }

    fn split(&self, first: Geometry) -> Reshape {
        Reshape {
            edge: self.edge,
            first,
            limit: self.limit,
            second: Geometry::Split,
        }
    }

    fn release(&self) -> Publish {
        Publish {
            body: self.body,
            revision: 1,
        }
    }

    fn resolve(&self, user: &Session<Model>) {
        match self.selection {
            Selection::Required(mate) => user
                .act(Repair {
                    mate,
                    face: faces(user)[1],
                })
                .unwrap(),
            Selection::Optional(locator) => user.act(Locator::edit(locator).anchor(None)).unwrap(),
        }
    }

    #[track_caller]
    fn witness(&self, e: Error) {
        let subject = match self.selection {
            Selection::Required(mate) => mate.id(),
            Selection::Optional(locator) => locator.id(),
        };
        assert_eq!(e.spec().gate_reason, Some("broken_reference"), "{e:?}");
        assert_eq!(e.spec().gate_subject, Some(subject));
    }
}

#[test]
fn protected_destinations_recheck_old_breaks_after_reopen_and_on_revert() {
    for (optional, diverge) in [(false, false), (false, true), (true, false), (true, true)] {
        let disk = RamDisk::new();
        let home = open(&disk);
        let (id, user) = grant_user(&home, "designer", ADMIN_RIGHTS, &ALL_SUPPLIERS);
        let drawing = Scene::new(&user, optional);
        let released = user.branches().create("released").unwrap();
        if diverge {
            user.branches().switch(released).unwrap();
            user.act(drawing.release()).unwrap();
            user.branches().switch(MAIN).unwrap();
        }
        user.act(drawing.split(Geometry::Edge)).unwrap();
        let split = user.pin().unwrap().commit();
        // The last source commit doesn't touch the broken mate or its feature.
        user.act(drawing.split(Geometry::Trimmed)).unwrap();
        OpsHome::new(&home).checkpoint().unwrap();
        drop(user);
        home.close().unwrap();
        drop(home);
        let home = open(&disk);
        let user = home.session(id).unwrap();
        let branches = user.branches();
        drawing.witness(user.act(drawing.release()).unwrap_err());
        branches.switch(released).unwrap();
        let before = user.branch_head().unwrap();
        drawing.witness(
            user.act(Reshape {
                edge: drawing.edge,
                first: Geometry::Edge,
                limit: drawing.limit,
                second: Geometry::Suppressed,
            })
            .unwrap_err(),
        );
        assert_eq!(user.branch_head().unwrap(), before);
        drawing.witness(user.act(drawing.split(Geometry::Edge)).unwrap_err());
        assert_eq!(user.branch_head().unwrap(), before);
        drawing.witness(branches.cherry_pick(split).unwrap_err());
        assert_eq!(user.branch_head().unwrap(), before);
        drawing.witness(branches.merge_branch(MAIN, None, None).unwrap_err());
        assert_eq!(user.branch_head().unwrap(), before);
        branches.switch(MAIN).unwrap();
        drawing.resolve(&user);
        let repair = user.pin().unwrap().commit();
        branches.switch(released).unwrap();
        branches.merge_branch(MAIN, None, None).unwrap();
        let landed = user.pin().unwrap().commit();
        assert_eq!(landed != repair, diverge);
        drawing.witness(branches.revert_commit(repair).unwrap_err());
        assert_eq!(user.pin().unwrap().commit(), landed);
    }
}

#[test]
fn a_fork_can_start_broken_but_neither_publish_nor_rewind_to_a_broken_head() {
    for optional in [false, true] {
        let home = open(&RamDisk::new());
        let (_, user) = grant_user(&home, "designer", ADMIN_RIGHTS, &ALL_SUPPLIERS);
        let drawing = Scene::new(&user, optional);
        user.act(drawing.split(Geometry::Edge)).unwrap();
        let broken = user.pin().unwrap().commit();
        let branches = user.branches();
        let released = branches.create("released").unwrap();
        branches.switch(released).unwrap();
        assert_eq!(user.pin().unwrap().commit(), broken);
        let before = user.branch_head().unwrap();
        // No scoped action check here. Only the branch can stop this edit.
        drawing.witness(user.act(drawing.split(Geometry::Trimmed)).unwrap_err());
        assert_eq!(user.branch_head().unwrap(), before);
        drawing.resolve(&user);
        let clean = user.branch_head().unwrap();
        drawing.witness(user.history().undo(&clean).unwrap_err());
        assert_eq!(user.branch_head().unwrap(), clean);
        user.act(drawing.split(Geometry::Trimmed)).unwrap();
    }
}

#[test]
fn redo_rechecks_a_broken_future_under_the_restored_policy() {
    for optional in [false, true] {
        let home = open(&RamDisk::new());
        let (_, user) = grant_user(&home, "designer", ADMIN_RIGHTS, &ALL_SUPPLIERS);
        let drawing = Scene::new(&user, optional);
        let branches = user.branches();
        let released = branches.create("released").unwrap();
        branches.switch(released).unwrap();
        let policy = branches.protection(released).unwrap();
        let ops = OpsHome::new(&home);
        ops.governance()
            .protect(released, BranchProtection::open())
            .unwrap();
        user.act(drawing.split(Geometry::Edge)).unwrap();
        ops.governance().protect(released, policy).unwrap();
        user.history().undo(&user.branch_head().unwrap()).unwrap();
        let clean = user.branch_head().unwrap();
        drawing.witness(user.history().redo(&clean).unwrap_err());
        assert_eq!(user.branch_head().unwrap(), clean);
    }
}
