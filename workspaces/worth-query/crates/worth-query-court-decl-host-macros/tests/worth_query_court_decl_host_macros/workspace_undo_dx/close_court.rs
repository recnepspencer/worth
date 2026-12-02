//! A retiring Home closes its live workspace watch.
use worth_query_host::facade::undo::UndoWatchEvent;
use worth_query_host::facade::{WorthQueryHomeRetirement, DEFAULT_HOST_EXECUTION_POLICY};

use super::*;

#[test]
fn a_retiring_home_closes_a_live_undo_watch() {
    on_each_medium("retire", |desk| {
        desk.labelled("Receive", "bolt", Edit::Receive(1));
        let session = desk.session().into_owned();
        let mut watch = session.undo().watch().expect("the watch opens");
        let Desk { home, .. } = desk;
        WorthQueryHomeRetirement::new(home)
            .try_retire(DEFAULT_HOST_EXECUTION_POLICY)
            .map_err(|(_, stop)| stop)
            .expect("the Home retires with the watch open");
        assert_eq!(watch.try_recv(), Some(UndoWatchEvent::Closed));
        assert_eq!(watch.try_recv(), None, "nothing follows Closed");
        assert!(matches!(
            session.undo().cursor(),
            Err(UndoDenial::HomeClosed)
        ));
    });
}
