//! Wide fields retain their own coordinates in diffs, history and live changes.

use worth_query_decl::{
    worth_program, Ability, BranchAuthorization, RebacPolicy, ScopeKey, WorthAction, WorthEntity,
    WorthQuery,
};
use worth_query_host::{Acted, ChangeKind, Frame, GrantTarget, Pace, Run, Session, MAIN};
use worth_query_open::{CursorKey, HomeConfig, RamDisk, RamMedia};
use worth_query_ops::PinnedSnapshotOpsExt;
use worth_query_ops::{OpsReadExt, OpsSessionExt};

use super::fixture::{clock, grant, HOME};

#[derive(WorthEntity)]
#[worth(name = "wide.row")]
pub struct Wide {
    pub f00: i64,
    pub f01: i64,
    pub f02: i64,
    pub f03: i64,
    pub f04: i64,
    pub f05: i64,
    pub f06: i64,
    pub f07: i64,
    pub f08: i64,
    pub f09: i64,
    pub f10: i64,
    pub f11: i64,
    pub f12: i64,
    pub f13: i64,
    pub f14: i64,
    pub f15: i64,
    pub f16: i64,
    pub f17: i64,
    pub f18: i64,
    pub f19: i64,
    pub f20: i64,
    pub f21: i64,
    pub f22: i64,
    pub f23: i64,
    pub f24: i64,
    pub f25: i64,
    pub f26: i64,
    pub f27: i64,
    pub f28: i64,
    pub f29: i64,
    pub f30: i64,
    pub f31: i64,
    pub f32: i64,
    pub f33: i64,
    pub f34: i64,
    pub f35: i64,
    pub f36: i64,
    pub f37: i64,
    pub f38: i64,
    pub f39: i64,
    pub f40: i64,
    pub f41: i64,
    pub f42: i64,
    pub f43: i64,
    pub f44: i64,
    pub f45: i64,
    pub f46: i64,
    pub f47: i64,
    pub f48: i64,
    pub f49: i64,
    pub f50: i64,
    pub f51: i64,
    pub f52: i64,
    pub f53: i64,
    pub f54: i64,
    pub f55: i64,
    pub f56: i64,
    pub f57: i64,
    pub f58: i64,
    pub f59: i64,
    pub f60: i64,
    pub f61: i64,
    pub f62: i64,
    pub f63: i64,
    pub f64: i64,
    pub f65: i64,
    pub f66: i64,
    pub f67: i64,
    pub f68: i64,
    pub f69: i64,
    pub f70: i64,
}

#[derive(WorthAction)]
#[worth(name = "wide.edit", writes(Wide))]
pub struct Edit {}

#[derive(WorthQuery)]
#[worth(name = "wide.all", from = Wide, ability = Read, order_by(f00))]
pub struct AllWide;

#[worth_query_host::action(
    name = "wide.act_an_edit_of_the_last_field_of_a_wide_row_is_reported_and_folded",
    writes(Wide)
)]
pub fn act_an_edit_of_the_last_field_of_a_wide_row_is_reported_and_folded(
    w: &mut worth_query_host::Draft<
        '_,
        WideProgram,
        ActAnEditOfTheLastFieldOfAWideRowIsReportedAndFolded,
    >,
) -> Result<worth_query_decl::EntityRef<Wide>, worth_query_host::Error> {
    w.insert(wide(1))
}

#[worth_query_host::action(
    name = "wide.act_an_edit_of_the_last_field_of_a_wide_row_is_reported_and_folded_2",
    writes(Wide)
)]
pub fn act_an_edit_of_the_last_field_of_a_wide_row_is_reported_and_folded_2(
    w: &mut worth_query_host::Draft<
        '_,
        WideProgram,
        ActAnEditOfTheLastFieldOfAWideRowIsReportedAndFolded2,
    >,
    row: worth_query_decl::EntityRef<Wide>,
) -> Result<(), worth_query_host::Error> {
    w.set(row, Wide::F68, 29)?;
    w.set(row, Wide::F70, 41)
}

worth_program! {
    pub struct WideProgram;
    name: "wide",



    declare: [Wide, Edit, AllWide, ActAnEditOfTheLastFieldOfAWideRowIsReportedAndFolded, ActAnEditOfTheLastFieldOfAWideRowIsReportedAndFolded2],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

const EDITOR: &[Ability] = &[Ability::Read, Ability::Write, Ability::Merge];

fn editor() -> Session<WideProgram> {
    let config = HomeConfig::new(HOME, clock(), CursorKey::new([7; 32]));
    let home =
        worth_query_open::HomeBuilder::<WideProgram>::new(RamMedia::new(&RamDisk::new()), config)
            .open()
            .unwrap()
            .0;
    let who = home
        .govern(|tx| tx.set_principal(b"editor", true))
        .unwrap()
        .0;
    grant(
        &home,
        ("editor", who),
        EDITOR,
        GrantTarget::Scope(ScopeKey::DEFAULT),
    );
    grant(
        &home,
        ("editor@main", who),
        EDITOR,
        GrantTarget::Branch(MAIN),
    );
    home.session(who).unwrap()
}

fn wide(value: i64) -> Wide {
    Wide {
        f00: value,
        f01: value,
        f02: value,
        f03: value,
        f04: value,
        f05: value,
        f06: value,
        f07: value,
        f08: value,
        f09: value,
        f10: value,
        f11: value,
        f12: value,
        f13: value,
        f14: value,
        f15: value,
        f16: value,
        f17: value,
        f18: value,
        f19: value,
        f20: value,
        f21: value,
        f22: value,
        f23: value,
        f24: value,
        f25: value,
        f26: value,
        f27: value,
        f28: value,
        f29: value,
        f30: value,
        f31: value,
        f32: value,
        f33: value,
        f34: value,
        f35: value,
        f36: value,
        f37: value,
        f38: value,
        f39: value,
        f40: value,
        f41: value,
        f42: value,
        f43: value,
        f44: value,
        f45: value,
        f46: value,
        f47: value,
        f48: value,
        f49: value,
        f50: value,
        f51: value,
        f52: value,
        f53: value,
        f54: value,
        f55: value,
        f56: value,
        f57: value,
        f58: value,
        f59: value,
        f60: value,
        f61: value,
        f62: value,
        f63: value,
        f64: value,
        f65: value,
        f66: value,
        f67: value,
        f68: value,
        f69: value,
        f70: value,
    }
}

#[test]
fn an_edit_of_the_last_field_of_a_wide_row_is_reported_and_folded() {
    let editor = editor();
    let (row, _) = (editor.act(Run::fresh(
        ActAnEditOfTheLastFieldOfAWideRowIsReportedAndFolded {},
    )))
    .and_then(Acted::executed)
    .unwrap();
    let before = editor.pin().unwrap();
    let mut stream = editor.changes().unwrap();
    let mut fold = editor
        .live(AllWide, Pace::immediate())
        .unwrap()
        .with_fold(Wide::F70);
    fold.poll().unwrap();
    assert_eq!(fold.folded().unwrap().sum, 1);
    (editor.act(Run::fresh(
        ActAnEditOfTheLastFieldOfAWideRowIsReportedAndFolded2 { row },
    )))
    .and_then(Acted::executed)
    .unwrap();
    let Frame::Delta(changed) = stream.poll().unwrap() else {
        panic!("the edit of the last field is a change");
    };
    assert_eq!(changed.len(), 1);
    assert_eq!(changed[0].entity, row.id());
    assert_eq!(
        changed[0].kind,
        ChangeKind::Updated {
            fields: vec![Wide::F68.id(), Wide::F70.id()]
        }
    );
    let after = editor.pin().unwrap();
    assert_eq!(after.diff_from(&before).unwrap(), changed);
    for (field, value) in [(Wide::F68.unplaced(), 29), (Wide::F70.unplaced(), 41)] {
        let history = after.why_changed(row, field, 2).unwrap();
        assert_eq!(history.len(), 2);
        assert_eq!(
            (history[0].commit, history[0].after),
            (after.commit(), Some(value))
        );
        assert_eq!(
            (history[1].commit, history[1].after),
            (before.commit(), Some(1))
        );
        assert_eq!(history[0].actor, None);
    }
    assert_eq!(
        after.why_changed(row, Wide::F69, 1).unwrap()[0].commit,
        before.commit()
    );
    assert!(after.why_changed(row, Wide::F68, 0).unwrap().is_empty());
    fold.poll().unwrap();
    assert_eq!(fold.folded().unwrap().sum, 41);
}
