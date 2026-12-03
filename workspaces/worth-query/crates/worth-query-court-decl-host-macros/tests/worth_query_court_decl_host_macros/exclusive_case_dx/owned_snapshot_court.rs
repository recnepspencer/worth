use super::program::ANGLE;
use super::retirement::SetStyle;
use super::schema::{ReadDimension, ReadNote, Style};
use super::{Sketch, Store};
use worth_query_host::facade::{WorthQueryOwnedSessionDenial, DEFAULT_HOST_EXECUTION_POLICY};

#[test]
fn an_owned_snapshot_pins_multiple_queries_and_releases_on_return() {
    for store in [Store::Memory, Store::Directory] {
        let sketch = Sketch::open_in(store, "owned-snapshot");
        let owned = sketch.session().into_owned();
        owned
            .snapshot(|snapshot| {
                let commit = snapshot.selected_commit().clone();
                let old = Some(Style::Bold { weight: 7 });
                let read_note = || {
                    snapshot.query(ReadNote { note: ANGLE }).unwrap()[0]
                        .style
                        .clone()
                };
                let read_dimension = || {
                    snapshot.query(ReadDimension { dimension: ANGLE }).unwrap()[0].notes[0]
                        .style
                        .clone()
                };
                assert_eq!(read_note(), old);
                std::thread::scope(|scope| {
                    scope
                        .spawn(|| {
                            sketch
                                .session()
                                .run(SetStyle {
                                    note: ANGLE,
                                    style: Style::Plain,
                                })
                                .unwrap();
                        })
                        .join()
                        .unwrap();
                });
                assert_eq!(read_dimension(), old);
                assert_eq!(read_note(), old);
                assert_eq!(snapshot.selected_commit(), &commit);
                assert_eq!(
                    sketch.session().query(ReadNote { note: ANGLE }).unwrap()[0].style,
                    Some(Style::Plain)
                );
            })
            .unwrap();

        sketch.home.retire(DEFAULT_HOST_EXECUTION_POLICY).unwrap();
        assert!(matches!(
            owned.snapshot(|_| ()),
            Err(WorthQueryOwnedSessionDenial::HomeClosed)
        ));
        if let Some(path) = sketch.path {
            std::fs::remove_dir_all(path).unwrap();
        }
    }
}
