//! An emitted blob discloses as its field does, to readers and producers.

use super::*;
use crate::suite::fixture::{entrant, VIEWER};

#[test]
fn a_sensitive_emitted_blob_is_withheld_from_a_viewer_and_hidden_from_a_stranger() {
    let (home, editor) = start(&RamDisk::new());
    insert(&editor, scene(1, 5000, 4)).unwrap();
    let [frame] = frames(&editor.pin().unwrap())[..] else {
        panic!("one frame")
    };
    let mask = |session: &Session<Studio>| {
        let pin = session.pin().unwrap();
        pin.open_blob(frame, Frame::MASK).map(|r| r.map(read_out))
    };
    let expected = encode_column(&picture(5, 0, 64)).unwrap();
    assert_eq!(mask(&editor).unwrap().unwrap(), expected.as_bytes());
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    assert_eq!(
        image(&viewer.pin().unwrap(), frame),
        Some(picture(4, 0, 5000))
    );
    assert!(matches!(
        mask(&viewer),
        Err(Error::Withheld { field: "mask" })
    ));
    let stranger = home.session(entrant(&home, "stranger")).unwrap();
    let hidden = stranger.blobs().open(frame, Frame::IMAGE).map(drop);
    assert!(matches!(hidden, Err(Error::NotFound(_))));
}

#[test]
fn an_output_read_from_a_sensitive_emitted_blob_is_withheld_from_a_viewer() {
    let (home, editor) = start(&RamDisk::new());
    insert(&editor, scene(1, 64, 4)).unwrap();
    let [frame] = frames(&editor.pin().unwrap())[..] else {
        panic!("one frame")
    };
    let digested = editor.pin().unwrap().produced::<Digest, _>(frame).unwrap();
    assert_eq!(digested, Some(digest(&picture(4, 0, 64))));
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    let withheld = viewer.pin().unwrap().produced::<Digest, _>(frame);
    assert!(
        matches!(withheld, Err(Error::Withheld { .. })),
        "{withheld:?}"
    );
}
