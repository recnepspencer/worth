use super::program::{ANGLE, FREE};
use super::schema::{ReadNote, Style};
use super::style_delta::{ChangeStyle, RemoveStyleOnly, WriteBoldOnly};
use super::{refused_write, Sketch, Store};
use worth_query_host::facade::primary_graph::WorthQueryApplicationAttemptDenialKind;

#[test]
fn erased_style_deltas_preserve_exact_write_and_remove_grants() {
    for store in [Store::Memory, Store::Directory] {
        let sketch = Sketch::open_in(store, "erased-style-delta");
        let session = sketch.session();
        let style = |note| session.query(ReadNote { note }).unwrap()[0].style.clone();
        let basis = || session.pin_snapshot().unwrap().selected_commit().clone();
        let bold = Some(Style::Bold { weight: 2 });

        assert_eq!(style(FREE), Some(Style::Plain));
        let unchanged = session
            .run(RemoveStyleOnly {
                note: FREE,
                next: Some(Style::Plain),
            })
            .expect("an equal value requires no write grant");
        assert_eq!(unchanged.receipt().emitted_effect_count(), 0);
        drop(unchanged);

        let before = basis();
        let denied = session
            .run(RemoveStyleOnly {
                note: FREE,
                next: bold.clone(),
            })
            .expect_err("the operation lacks the new case write");
        assert_eq!(
            refused_write(&denied).kind(),
            WorthQueryApplicationAttemptDenialKind::UndeclaredEffect
        );
        assert_eq!(basis(), before);
        assert_eq!(style(FREE), Some(Style::Plain));

        session
            .run(ChangeStyle {
                note: FREE,
                next: bold.clone(),
            })
            .unwrap();
        assert_eq!(style(FREE), bold);

        let before = basis();
        let denied = session
            .run(WriteBoldOnly {
                note: ANGLE,
                next: None,
            })
            .expect_err("writing Bold grants sibling removal but cannot retract Bold");
        assert_eq!(
            refused_write(&denied).kind(),
            WorthQueryApplicationAttemptDenialKind::UndeclaredEffect
        );
        assert_eq!(basis(), before);
        assert_eq!(style(ANGLE), Some(Style::Bold { weight: 7 }));

        session
            .run(RemoveStyleOnly {
                note: FREE,
                next: None,
            })
            .unwrap();
        assert_eq!(style(FREE), None);
        session
            .run(ChangeStyle {
                note: FREE,
                next: bold.clone(),
            })
            .unwrap();
        assert_eq!(style(FREE), bold);
        drop(session);
        let sketch = sketch.reopen();
        assert_eq!(
            sketch.session().query(ReadNote { note: FREE }).unwrap()[0].style,
            bold
        );
    }
}
