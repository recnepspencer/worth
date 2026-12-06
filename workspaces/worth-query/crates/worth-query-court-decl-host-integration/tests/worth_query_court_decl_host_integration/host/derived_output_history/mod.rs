//! Demand the selected publication and read its owned items across workspace navigation.
mod edit;
mod producer;
mod program;
mod schema;

use self::{edit::SetInput, producer::Demand, program::*, schema::ReadSet};
use worth_foundational::facade::RecordedCommitIdentity;
use worth_query_host::{
    facade::{
        admission::authenticated_principal::WorthQueryAdmissionClock,
        application_entry::{
            WorthQueryApplicationOutputDemandProgress, WorthQueryOutputDemandControls,
        },
        WorkspaceGestureAdoption, WorthQueryHomeOpenDisposition,
    },
    Session,
};

const INPUT: u64 = 1;
const BASELINE: u64 = 10;
const CHANGED: u64 = 13;
const LABEL: &str = "Change input";

#[test]
fn the_derived_output_remains_demandable_after_undoing_an_adopted_gesture() {
    demand_across_history(1, |home, session| {
        let before = session.undo().cursor().unwrap().head;
        let owner = session.clone().into_owned();
        let gesture = owner.begin_gesture(LABEL).unwrap();
        for value in [11, 12, CHANGED] {
            gesture.with_session(|fork| {
                edit_and_publish(home, fork, value);
            });
            assert_eq!(session.undo().cursor().unwrap().head, before);
        }
        let WorkspaceGestureAdoption::AdoptedWithPin { receipt, snapshot } = gesture
            .adopt_and_pin()
            .unwrap_or_else(|(_, cause)| panic!("{cause:?}"))
        else {
            panic!("the adopted revision pins");
        };
        assert_eq!(snapshot.selected_commit(), &receipt.commit);
    });
}

#[test]
fn the_derived_output_remains_demandable_after_undoing_an_ordinary_edit() {
    // A decoupled publication and an ordinary input edit are separate commits.
    demand_across_history(2, |home, session| edit_and_publish(home, session, CHANGED));
}

fn demand_across_history(steps: usize, edit: impl FnOnce(&DirectoryHome, &Session<'_, Program>)) {
    let directory = worth_harness::tooling::fixture_path::unique_path("derived-output-history");
    let clock = WorthQueryAdmissionClock::system();
    let home = open(&directory, &clock);
    let session = home.local_session(local_principal(), &clock).unwrap();

    edit_and_publish(&home, &session, BASELINE);
    let baseline = session.undo().cursor().unwrap().head;
    edit(&home, &session);
    drop(session);
    let session = home.local_session(local_principal(), &clock).unwrap();
    demand(&home, &session).expect("demand on the edited head");
    assert_items(&session, CHANGED);
    let cursor = session.undo().cursor().unwrap();
    if steps == 1 {
        assert_eq!(cursor.next_undo_label.as_deref(), Some(LABEL));
    }
    let edited = cursor.head;

    let owner = session.into_owned();
    let mut undone = owner.undo().undo(edited).unwrap();
    for _ in 1..steps {
        undone = owner.undo().undo(undone.current_head).unwrap();
    }
    assert_eq!(
        undone.current_head.selected_commit(),
        baseline.selected_commit()
    );
    assert!(undone.cursor.can_redo);
    let live = owner
        .with_session(|session| {
            assert_items(session, BASELINE);
            demand(&home, session).and_then(|()| demand(&home, session))
        })
        .unwrap();
    assert_eq!(owner.undo().cursor().unwrap(), undone.cursor);
    drop((owner, home));

    let home = open(&directory, &clock);
    assert_eq!(
        home.open_disposition(),
        WorthQueryHomeOpenDisposition::Opened
    );
    let session = home.local_session(local_principal(), &clock).unwrap();
    let reopened = session.undo().cursor().unwrap();
    assert_eq!(
        RecordedCommitIdentity::from(*reopened.head.selected_commit()),
        (*baseline.selected_commit()).into()
    );
    assert!(reopened.can_redo);
    assert_items(&session, BASELINE);
    let cold = demand(&home, &session).and_then(|()| demand(&home, &session));
    assert_eq!(session.undo().cursor().unwrap(), reopened);

    let redone = session.into_owned();
    let mut outcome = redone.undo().redo(reopened.head).unwrap();
    for _ in 1..steps {
        outcome = redone.undo().redo(outcome.current_head).unwrap();
    }
    assert_eq!(
        RecordedCommitIdentity::from(*outcome.current_head.selected_commit()),
        (*edited.selected_commit()).into()
    );
    let redo_demand = redone
        .with_session(|session| {
            assert_items(session, CHANGED);
            demand(&home, session)
        })
        .unwrap();
    assert_eq!(redone.undo().cursor().unwrap(), outcome.cursor);
    drop((redone, home));
    std::fs::remove_dir_all(directory).unwrap();

    assert!(
        live.is_ok() && cold.is_ok() && redo_demand.is_ok(),
        "demand after undo: live {live:?}, cold {cold:?}; demand after redo: {redo_demand:?}"
    );
}

fn edit_and_publish(home: &DirectoryHome, session: &Session<'_, Program>, value: u64) {
    session
        .run(SetInput { id: INPUT, value })
        .expect("the input edit commits");
    demand(home, session).expect("the edited input publishes its outputs");
    assert_items(session, value);
}

fn assert_items(session: &Session<'_, Program>, expected: u64) {
    let rows = session
        .query(ReadSet { id: INPUT })
        .expect("read committed items");
    let [set] = rows.as_slice() else {
        panic!("the committed output set is present");
    };
    let mut items: Vec<_> = set
        .items
        .iter()
        .map(|item| (item.key, item.value))
        .collect();
    items.sort_unstable();
    assert_eq!(items, (0..6).map(|key| (key, expected)).collect::<Vec<_>>());
}

fn demand(home: &DirectoryHome, session: &Session<'_, Program>) -> Result<(), String> {
    let compute = session.compute();
    let scope = session.fresh_scope();
    let mut demand = session
        .request(&scope)
        .demand(Demand(INPUT))
        .controls(WorthQueryOutputDemandControls::host_policy())
        .start_in_program::<_, OutputGraph>(home.runtime())
        .map_err(|denial| format!("{denial:?}"))?
        .into_continuation();
    for _ in 0..16 {
        match compute
            .advance_demand(&mut demand)
            .map_err(|denial| format!("{denial:?}"))?
        {
            WorthQueryApplicationOutputDemandProgress::Settled(_) => {
                demand.close();
                return Ok(());
            }
            WorthQueryApplicationOutputDemandProgress::Progressed
            | WorthQueryApplicationOutputDemandProgress::Pending => {}
        }
    }
    panic!("the derived output demand did not settle");
}
