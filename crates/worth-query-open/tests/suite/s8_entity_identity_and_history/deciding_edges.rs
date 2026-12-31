use super::*;
use crate::suite::one_job::{runs, AskOnce};
use worth_query_ops::PinnedSnapshotOpsExt;

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name="s8hist.visible", question=EntityRef<Node>, output=u64, reads(Node::LABEL))]
pub struct Visible;

worth_program! {
    pub struct Paths;
    name: "s8hist.paths",
    entities: [Node],
    relations: [Parent, Conflict],
    actions: [Mutate],
    recipes: [Visible],
    authorization: BranchAuthorization::all_from(
        RebacPolicy::new()
            .path(PathRule::allow(Rights::of(&[Ability::Read]))
                .hop(Hop::out(Parent::RELATION.kind()))
                .hop(Hop::out(Parent::RELATION.kind())))
            .deny_on_relation(Conflict::RELATION.kind(), Rights::of(&[Ability::Read]))
    ),
}

#[test]
fn new_intermediate_and_conflict_edges_revalidate_existing_readings() {
    let home =
        worth_query_open::HomeBuilder::<Paths>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_recipe::<Visible>(|r, row| Ok(u64::from(r.get_row(*row)?.is_some())));
    let home = home.open().unwrap().0;
    let (admin, reader) = setup_roles(&home, true);
    let admin = home.session(admin).unwrap();
    let reader = home.session(reader).unwrap();
    let (row, _) = act(&admin, shared_scope(), |d| d.insert(node("existing")));
    let observe = || {
        let pin = reader.pin().unwrap();
        let visible = || pin.once::<Visible>(row).unwrap();
        let (output, runs) = runs::<_, Visible, _>(&home, &pin, visible);
        assert_eq!(output, 1);
        (runs, pin.disclosure_fingerprint().unwrap())
    };
    let (runs, before) = observe();
    assert_eq!(runs, 1);
    assert_eq!(observe(), (0, before));
    let (middle, _) = act(&admin, shared_scope(), |d| {
        let middle = d.insert(node("middle"))?;
        d.relate::<Parent>(row, middle)?;
        Ok(middle)
    });
    let (runs, first) = observe();
    assert_eq!(runs, 1);
    assert_ne!(first, before);
    for path in [true, false] {
        let (_, prior) = observe();
        act(&admin, shared_scope(), |d| {
            let endpoint = d.insert(node("endpoint"))?;
            if path {
                d.relate::<Parent>(middle, endpoint)
            } else {
                d.relate::<Conflict>(row, endpoint)
            }
        });
        let (runs, after) = observe();
        assert_eq!(runs, 1);
        assert_ne!(after, prior);
    }
}
