//! Moving a registered row with an unchanged ordered key preserves its posting.

use worth_query_decl::{
    worth_program, BranchAuthorization, RebacPolicy, ScopeKey, WorthAction, WorthEntity,
    WorthManagedIndex, WorthQuery,
};
use worth_query_host::{Acted, GrantTarget, Run, SnapshotRead};
use worth_query_open::{RamDisk, RamMedia};
use worth_query_ops::OpsDraftAdvancedExt;

use super::super::fixture::{config, grant, principal, EDITOR, SCOPE};

#[derive(WorthEntity)]
#[worth(name = "directory.member", principal)]
pub struct Member {
    pub code: i64,
    pub rank: i64,
}

#[derive(WorthManagedIndex)]
#[worth(name = "directory.by_code", on = Member, ordered(code))]
pub struct ByCode;

#[derive(WorthQuery)]
#[worth(name = "directory.members_by_code", from = Member, ability = Read, order_by(rank))]
pub struct MembersByCode {
    pub code: i64,
}

#[derive(WorthAction)]
#[worth(name = "directory.place", writes(Member))]
pub struct Place {}

worth_program! {
    pub struct Directory;
    name: "directory",
    entities: [Member],
    indexes: [ByCode],
    queries: [MembersByCode],
    actions: [Place],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn round_trip(destination: ScopeKey, replace: bool) -> Vec<usize> {
    let home =
        worth_query_open::HomeBuilder::<Directory>::new(RamMedia::new(&RamDisk::new()), config())
            .open()
            .unwrap()
            .0;
    let writer = principal(&home, "writer", EDITOR);
    grant(
        &home,
        ("destination", writer),
        EDITOR,
        GrantTarget::Scope(destination),
    );
    let editor = home.session(writer).unwrap();
    let id = home
        .govern(|tx| tx.set_principal(b"member", true))
        .unwrap()
        .0;
    let row = || Member { code: 1, rank: 7 };
    let (member, _) = editor
        .act(Run::fresh(writer, Place {}), |w, _| {
            w.place_principal(id, row())
        })
        .and_then(Acted::executed)
        .unwrap();
    let observe = || {
        let pin = editor.pin().unwrap();
        assert!(pin.exists(member).unwrap());
        let read = pin.view(member).unwrap();
        assert_eq!((read.code, read.rank), (1, 7));
        let result = pin.query(MembersByCode { code: 1 }).unwrap();
        assert!(result.rows().iter().all(|found| found.entity() == id));
        result.rows().len()
    };
    let mut counts = vec![observe()];
    for scope in [destination, SCOPE] {
        editor
            .act(Run::fresh(writer, Place {}), |w, _| {
                if replace {
                    w.delete(member)?;
                    w.in_scope(scope)
                        .place_principal(member.id(), row())
                        .map(drop)
                } else {
                    w.move_scope(member, scope)
                }
            })
            .and_then(Acted::executed)
            .unwrap();
        counts.push(observe());
    }
    counts
}

#[test]
fn ordered_index_after_a_move_to_a_lower_cluster_keeps_the_same_principal() {
    let counts = [
        ScopeKey::__from_raw_storage(5),
        ScopeKey::__from_raw_storage(u64::MAX - 64),
    ]
    .map(|scope| [round_trip(scope, true), round_trip(scope, false)]);
    assert_eq!(counts, [[[1, 1, 1]; 2]; 2]);
}
