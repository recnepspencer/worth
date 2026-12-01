//! Exit the Directory Home after the original claims execution, before the handler decides.
use super::*;
use std::process::Command;
use worth_foundational::facade::{
    HomeIdentity, ProgramSupportObligationIdentity, ValueDecodeBounds,
};
use worth_query_host::facade::application_entry::WorthQuerySourceOnlyAdvance;

const CHILD_HOME: &str = "WORTH_COURT_INTERRUPTED_ORIGINAL_HOME";
const CUT_STATUS: i32 = 47;

pub(in crate::branch_merge_dx) fn cut_before_stock_decision(input: &EditStock) {
    if input.by == u64::MAX && std::env::var_os(CHILD_HOME).is_some() {
        std::process::exit(CUT_STATUS);
    }
}

#[test]
fn the_reopened_original_closes_when_its_native_key_proves_no_effect() {
    let path = match std::env::var_os(CHILD_HOME) {
        Some(path) => {
            cut_child(path.into());
            unreachable!("the child exits in the stock decision");
        }
        None => home_path("interrupted-original"),
    };
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "branch_merge_dx::obligation_court::interrupted_original::the_reopened_original_closes_when_its_native_key_proves_no_effect", "--nocapture"])
        .env(CHILD_HOME, &path)
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(CUT_STATUS),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let identity_bytes = std::fs::read(path.with_extension("original-identity")).unwrap();
    let (home, acquire) = identity_bytes.split_at(16);
    let identity = ProgramSupportObligationIdentity::from_recorded(
        HomeIdentity::from_observed_bytes(home.try_into().unwrap()).unwrap(),
        std::num::NonZeroU64::new(u64::from_le_bytes(acquire.try_into().unwrap())).unwrap(),
    );
    let room = Stockroom::open(Some(path), 0);
    let session = room.session();
    let scope = session.fresh_scope();
    let request = session.request(&scope);
    assert!(session
        .branches()
        .has_open_obligations(room.main())
        .unwrap());
    let description =
        WorthQueryOriginalOperation::readmit_native::<_, EditStock, StockProgram, EditStockAction>(
            identity,
            &request,
            room.home.runtime(),
            ValueDecodeBounds::new(16384, 2048, 256, 64),
        )
        .unwrap();
    let original = description
        .retain_operation::<StockProgram, EditStockAction>(room.home.runtime())
        .map_err(|(_, cause)| cause)
        .unwrap();
    let WorthQuerySourceOnlyAdvance::Terminal(stopped) = original.advance(&request) else {
        panic!("the native key proves the interrupted operation had no effect");
    };
    stopped.close(&request).map_err(|(_, cause)| cause).unwrap();
    assert!(!session
        .branches()
        .has_open_obligations(room.main())
        .unwrap());
}

fn cut_child(path: PathBuf) {
    let room = Stockroom::open(Some(path.clone()), 0);
    let session = room.session();
    let scope = session.fresh_scope();
    let request = session.request(&scope);
    let original = request
        .mutate(EditStock {
            by: u64::MAX,
            ..edit_intent()
        })
        .without_source()
        .idempotency_owned(120)
        .map_err(|(_, _, cause)| cause)
        .unwrap()
        .retain_durable_operation::<StockProgram, EditStockAction>(&request, room.home.runtime())
        .map_err(|(_, cause)| cause)
        .unwrap();
    let identity = original.original_identity().unwrap();
    let bytes = [
        identity.home().bytes().as_slice(),
        &identity.acquire_position().get().to_le_bytes(),
    ]
    .concat();
    std::fs::write(path.with_extension("original-identity"), bytes).unwrap();
    let _ = original.advance(&request);
}
