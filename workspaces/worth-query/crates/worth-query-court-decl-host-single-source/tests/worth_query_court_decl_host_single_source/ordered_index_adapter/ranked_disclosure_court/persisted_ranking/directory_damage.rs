//! Damage an actual Store extent after the owning Directory Home has closed.
use super::*;
use std::{
    fs::{self, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
};

#[test]
fn directory_rebuilds_from_source_when_the_posting_extent_is_damaged() {
    let location = std::env::temp_dir().join(format!(
        "worth-ranked-damaged-extent-{}",
        std::process::id(),
    ));
    fs::create_dir(&location).unwrap();
    let directory = RankedSourceDirectory(location);
    let corpus = SEED
        .iter()
        .map(|&(key, title, _, _)| (key, title))
        .collect::<Vec<_>>();
    let expected = authorized_winner(&corpus);
    let emissions = Arc::new(AtomicUsize::new(0));
    let damage = Arc::new(AtomicBool::new(false));
    let home = open(&directory.0, true, &emissions, &damage);
    let lease = home_lease();
    let execution = ExecutionRequest::leased(&lease);
    {
        let scope = request_scope();
        let session = home.session(authenticate_operator(
            home.runtime().installed_schema(),
            &scope,
        ));
        let request = session.request(&scope);
        rebuild_ranking(&request);
        assert_eq!(winners(&request, "term"), expected);
    }
    home.checkpoint(&execution).unwrap();
    home.close(&execution).unwrap().reclaim();
    assert_eq!(damage_posting_extent(&directory.0), 1);
    emissions.store(0, Ordering::Relaxed);
    let reopened = open(&directory.0, false, &emissions, &damage);
    {
        let scope = request_scope();
        let session = reopened.session(authenticate_operator(
            reopened.runtime().installed_schema(),
            &scope,
        ));
        assert_eq!(winners(&session.request(&scope), "term"), expected);
    }
    assert_eq!(emissions.load(Ordering::Relaxed), SEED.len());
    reopened.close(&execution).unwrap().reclaim();
}

fn damage_posting_extent(path: &Path) -> usize {
    // Relational's managed-index chunk frame; its first chunk's payload
    // begins the managed artifact.
    const FRAME: &[u8] = b"WORTH-REL-MBR1\n\0\x01\x04\x84\xa8position";
    const BODY: &[u8] = b"filler";
    let mut damaged = 0;
    for entry in fs::read_dir(path).unwrap() {
        let entry = entry.unwrap();
        let kind = entry.file_type().unwrap();
        if kind.is_dir() {
            damaged += damage_posting_extent(&entry.path());
        } else if kind.is_file() && entry.metadata().unwrap().len() <= 32 * 1024 * 1024 {
            let mut file = OpenOptions::new()
                .read(true)
                .write(true)
                .open(entry.path())
                .unwrap();
            let mut contents = Vec::new();
            file.read_to_end(&mut contents).unwrap();
            for (start, window) in contents.windows(FRAME.len()).enumerate() {
                if window != FRAME {
                    continue;
                }
                let body = contents[start..]
                    .windows(BODY.len())
                    .position(|window| window == BODY)
                    .unwrap();
                let offset = start + body;
                file.seek(SeekFrom::Start(offset as u64)).unwrap();
                file.write_all(&[contents[offset] ^ 1]).unwrap();
                file.sync_data().unwrap();
                damaged += 1;
            }
        }
    }
    damaged
}
