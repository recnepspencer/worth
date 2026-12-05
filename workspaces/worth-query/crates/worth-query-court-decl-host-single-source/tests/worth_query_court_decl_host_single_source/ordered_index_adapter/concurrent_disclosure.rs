use std::sync::Barrier;

use super::merge_court::{open, session};
use crate::directory::TestDirectory;

#[test]
fn concurrent_first_head_disclosures_share_the_directory_key() {
    const READERS: usize = 8;
    let directory = TestDirectory::new("concurrent-head-disclosure");
    let home = &open(Some(directory.path()), true);
    let start = &Barrier::new(READERS);
    let branch = session(home).branch();
    let disclosed = std::thread::scope(|threads| {
        let readers: Vec<_> = (0..READERS)
            .map(|_| {
                threads.spawn(|| {
                    let session = session(home);
                    start.wait();
                    session.branches().disclose_head(branch)
                })
            })
            .collect();
        readers
            .into_iter()
            .map(|reader| reader.join().unwrap())
            .collect::<Vec<_>>()
    });
    let first = disclosed[0].as_ref().expect("first head disclosure");
    for disclosure in &disclosed {
        assert_eq!(
            disclosure.as_ref().expect("concurrent head disclosure"),
            first
        );
    }
}
