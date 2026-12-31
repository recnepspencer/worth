use super::*;

#[test]
fn attaching_a_raster_is_an_edit_and_session_open_selects_the_current_field() {
    let home = open(&RamDisk::new());
    let (s, faces) = sheet(&home);
    let personal = s.branch().unwrap();
    let upload = s.blob_writer().unwrap();
    let lease = upload.lease();
    drop(upload);
    let resumed = s.resume_upload(lease).unwrap();
    let staged = resumed.commit().unwrap();
    s.abort_staged(staged).unwrap();
    s.branches().switch(worth_query_host::MAIN).unwrap();
    let digest = s.branches().review(personal).unwrap().digest();
    s.branches()
        .merge_branch(personal, Some(digest), None)
        .unwrap();
    let face = faces[0].0;
    let attach = |pixel| {
        let bytes = encode_column(&Raster {
            pixels: vec![pixel; 32_768],
        })
        .unwrap()
        .into_vec();
        let mut writer = s.blob_writer().unwrap();
        writer.push(&bytes).unwrap();
        let ticket = writer.commit().unwrap();
        s.act::<Edit, _>(Run::Fresh, face.id(), None, |w| {
            w.attach_blob(face, Face::RASTER, ticket)
        })
        .unwrap()
        .executed()
        .unwrap();
        bytes
    };
    let first = attach(1);
    let held = s.pin().unwrap();
    let mut reader = s.open_blob(face, Face::RASTER).unwrap().unwrap();
    let second = attach(2);
    let current = s.pin().unwrap();
    assert_ne!(held.commit(), current.commit());
    assert_ne!(
        held.row(face).unwrap().raster,
        current.row(face).unwrap().raster
    );
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes).unwrap();
    assert_eq!(bytes, first);
    bytes.clear();
    s.open_blob(face, Face::RASTER)
        .unwrap()
        .unwrap()
        .read_to_end(&mut bytes)
        .unwrap();
    assert_eq!(bytes, second);
    s.undo(&s.branch_head().unwrap()).unwrap();
    assert_eq!(s.pin().unwrap().commit(), held.commit());
    assert_eq!(
        s.redo_choices(&s.branch_head().unwrap())
            .unwrap()
            .iter()
            .map(|offer| offer.line())
            .collect::<Vec<_>>(),
        [held.branch()]
    );
    attach(3);
    assert_ne!(s.pin().unwrap().commit(), held.commit());
    assert_eq!(
        s.redo(&s.branch_head().unwrap()).unwrap_err().spec().code,
        "REL_NOTHING_TO_REDO"
    );
}
