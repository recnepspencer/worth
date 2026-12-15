//! A reopened home keeps only the references of the blobs its settled
//! sets attached, so a downstream read that the emitting producer does not
//! rerun for reads the content back from the blob store.

use super::*;

#[test]
fn after_reopen_a_downstream_read_takes_an_emitted_blob_from_the_store() {
    let disk = RamDisk::new();
    let (home, session) = start(&disk);
    let id = insert(&session, scene(2, 5000, 3)).unwrap();
    let images = [picture(3, 0, 5000), picture(3, 1, 5000)];
    let shown = images.iter().map(digest).fold(0, u64::wrapping_add);
    let album = |session: &Session<Studio>| session.pin().unwrap().produced::<Album, _>(id);
    assert_eq!(album(&session).unwrap(), Some(shown));
    let who = session.principal();
    drop((session, home));

    let home = open(RamMedia::new(&disk), config());
    let session = home.session(who).unwrap();
    // The render reads no salt, so only the album reruns: it reads the set
    // the reopen restored, which holds references and no content.
    act(&session, |d| d.set(id, Scene::SALT, 5)).unwrap();
    assert_eq!(album(&session).unwrap(), Some(shown.wrapping_add(5)));
    let pin = session.pin().unwrap();
    for (frame, expected) in frames(&pin).into_iter().zip(&images) {
        assert_eq!(image(&pin, frame), Some(expected.clone()));
    }
    // A new render attaches new content, which the album reads as staged.
    act(&session, |d| d.set(id, Scene::SEED, 4)).unwrap();
    let images = [picture(4, 0, 5000), picture(4, 1, 5000)];
    let shown = images.iter().map(digest).fold(5, u64::wrapping_add);
    assert_eq!(album(&session).unwrap(), Some(shown));
}
