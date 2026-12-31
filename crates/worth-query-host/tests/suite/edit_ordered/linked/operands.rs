use super::*;
use worth_query_host::SnapshotRead;

fn invalid_keys() -> [IndexProbe; 5] {
    [
        IndexProbe::Exact(Value::UInt(3)),
        IndexProbe::Exact(Value::text("3")),
        IndexProbe::All(vec![Value::Int(3), Value::UInt(3)]),
        IndexProbe::Any(vec![Value::text("3"), Value::Int(3)]),
        IndexProbe::Range(Value::Int(1), Value::UInt(4)),
    ]
}

#[test]
fn committed_probes_reject_mistyped_operands_even_when_the_index_is_empty() {
    let home = open(&RamDisk::new());
    let who = principal(&home, "writer", EDITOR);
    let editor = home.session(who).unwrap();
    let pin = editor.pin().unwrap();
    for bad in invalid_keys() {
        assert!(matches!(
            pin.probe::<ByTag>(&bad),
            Err(Error::Unsupported { .. })
        ));
    }
    assert!(matches!(
        pin.probe::<BySpan>(&IndexProbe::Stab(Value::UInt(3))),
        Err(Error::Unsupported { .. })
    ));
    let wrong_dimension = SpatialBox::new([0.; 3], [1.; 3]).unwrap();
    assert!(matches!(
        pin.probe::<ByArea>(&IndexProbe::overlapping(wrong_dimension).unwrap()),
        Err(Error::Unsupported { .. })
    ));
}

#[test]
fn mistyped_probe_discards_an_ordered_write() {
    let home = open(&RamDisk::new());
    let who = principal(&home, "writer", EDITOR);
    let editor = home.session(who).unwrap();
    let (id, _) = editor
        .act::<Change, _>(Run::Fresh, who, None, |d| {
            let book = d.insert(Book { label: 1 })?;
            d.insert_owned(book, entry(3))
        })
        .and_then(Acted::executed)
        .unwrap();
    for bad in invalid_keys() {
        assert!(matches!(
            editor.pin().unwrap().probe::<ByTag>(&bad),
            Err(Error::Unsupported { .. })
        ));
        let outcome = editor
            .act::<Change, _>(Run::Fresh, who, None, |d| {
                d.edit_ordered(
                    &[false, true],
                    |view, &read| {
                        if read {
                            view.probe::<ByTag>(&bad)?;
                        }
                        Ok::<_, Error>(read)
                    },
                    |stage, read| {
                        if !read {
                            stage.set(id, Entry::END, 9)?;
                        }
                        Ok(())
                    },
                )
            })
            .and_then(Acted::executed);
        assert!(matches!(outcome, Err(Error::Unsupported { .. })));
        assert_eq!(editor.pin().unwrap().view(id).unwrap().end, 5);
    }
}
