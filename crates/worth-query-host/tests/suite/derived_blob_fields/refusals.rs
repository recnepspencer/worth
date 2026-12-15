//! What an attachment or a producer's blob read refuses: a second blob
//! for one field, a slot another evaluation put, and a blob no producer
//! attached, such as an upload.

use super::*;
use std::sync::{Arc, Mutex};
use worth_query_host::Slot;

fn refused(outcome: Result<EntityRef<Scene>, Error>, why: &str) {
    match outcome {
        Err(Error::ProducerRefused { reason }) => assert!(reason.contains(why), "{reason}"),
        other => panic!("expected a refusal for {why}, got {other:?}"),
    }
}

#[test]
fn a_blob_attached_twice_or_to_a_foreign_slot_refuses_the_commit() {
    let kept: Arc<Mutex<Option<Slot<Frame>>>> = Arc::default();
    let held = kept.clone();
    let disk = RamDisk::new();
    let home = Home::<Studio>::builder(RamMedia::new(&disk), config())
        .produce_rows::<Render, Scene>(move |reads, id, rows| {
            let seed = reads.field(id, Scene::SEED)?;
            let row = Frame {
                number: 0,
                image: None,
                mask: None,
            };
            let slot = rows.put(b"a", row)?;
            if seed == 2 {
                let foreign = held.lock().unwrap().take().unwrap();
                rows.attach_blob(&foreign, Frame::IMAGE, &picture(0, 0, 4))?;
            }
            rows.attach_blob(&slot, Frame::IMAGE, &picture(0, 0, 4))?;
            if seed == 0 {
                rows.attach_blob(&slot, Frame::IMAGE, &picture(0, 0, 5))?;
            }
            *held.lock().unwrap() = Some(slot);
            Ok(1)
        })
        .produce::<Digest, Frame>(|_, _| Ok(0))
        .produce::<Album, Scene>(|_, _| Ok(0))
        .open()
        .unwrap()
        .0;
    let session = home.session(principal(&home, "editor", EDITOR)).unwrap();
    refused(insert(&session, scene(1, 4, 0)), "attached twice");
    assert!(frames(&session.pin().unwrap()).is_empty());
    insert(&session, scene(1, 4, 1)).unwrap();
    assert!(kept.lock().unwrap().is_some());
    refused(insert(&session, scene(1, 4, 2)), "foreign slot");
    assert_eq!(frames(&session.pin().unwrap()).len(), 1);
}

/// A cover uploaded for the scene, ready to attach.
fn upload(session: &Session<Studio>) -> worth_query_host::StagedBlobId {
    let mut writer = session.blobs().writer().unwrap();
    writer
        .push(encode_column(&picture(9, 0, 32)).unwrap().as_bytes())
        .unwrap();
    writer.commit().unwrap()
}

#[test]
fn a_producer_reading_an_uploaded_or_copied_blob_refuses_the_commit() {
    let disk = RamDisk::new();
    let home = Home::<Studio>::builder(RamMedia::new(&disk), config())
        .produce_rows::<Render, Scene>(|reads, id, rows| {
            // The second scene's render copies the uploaded cover's
            // reference into its frame instead of attaching content.
            let copied = match reads.field(id, Scene::SEED)? {
                2 => reads.field(id, Scene::COVER)?,
                _ => None,
            };
            let row = Frame {
                number: 0,
                image: copied,
                mask: None,
            };
            rows.put(b"a", row)?;
            Ok(1)
        })
        .produce::<Digest, Frame>(|reads, id| {
            Ok(reads.blob(id, Frame::IMAGE)?.map_or(0, |p| digest(&p)))
        })
        .produce::<Album, Scene>(|reads, id| match reads.field(id, Scene::SEED)? {
            1 => Ok(reads.blob(id, Scene::COVER)?.map_or(0, |p| digest(&p))),
            _ => Ok(0),
        })
        .open()
        .unwrap()
        .0;
    let session = home.session(principal(&home, "editor", EDITOR)).unwrap();
    for seed in [1, 2] {
        let cover = upload(&session);
        let outcome = act(&session, |d| {
            let id = d.insert(scene(1, 32, seed))?;
            d.attach_blob(id, Scene::COVER, cover)?;
            Ok(id)
        });
        refused(outcome.map(|(id, _)| id), "only blobs producers attach");
    }
    assert!(frames(&session.pin().unwrap()).is_empty());
}
