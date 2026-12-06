use std::{
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc,
    time::Duration,
};

use worth_harness::tooling::fixture_path::unique_path;
use worth_query_host::facade::{ApplicationHomePhysicalRefusalKind, WorthQueryDirectoryOpenDenial};

use super::{put, Directory, ReadBytes, ENTRY};

const ROLE: &str = "WORTH_DIRECTORY_CUSTODY_ROLE";
const PATH: &str = "WORTH_DIRECTORY_CUSTODY_PATH";
const REVISION: &str = "WORTH_DIRECTORY_CUSTODY_REVISION";
const READY: &str = "DIRECTORY_CUSTODY_READY=";
const PAYLOAD: &[u8] = b"committed before process exit";

#[test]
fn directory_refuses_second_process_then_reopens_after_clean_close() {
    exercise(
        "directory_refuses_second_process_then_reopens_after_clean_close",
        false,
    );
}

#[test]
fn directory_refuses_second_process_then_reopens_after_kill() {
    exercise(
        "directory_refuses_second_process_then_reopens_after_kill",
        true,
    );
}

fn exercise(test: &str, kill: bool) {
    match std::env::var(ROLE).as_deref() {
        Ok("owner") => hold_and_close(),
        Ok("reader") => read_after_exit(),
        Ok(role) => panic!("unknown Directory process role: {role}"),
        Err(std::env::VarError::NotPresent) => contend_and_reopen(test, kill),
        Err(cause) => panic!("invalid Directory process role: {cause}"),
    }
}

fn child(test: &str, path: &Path, role: &str) -> Command {
    let module = module_path!().split_once("::").unwrap().1;
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args(["--exact", &format!("{module}::{test}"), "--nocapture"])
        .env(ROLE, role)
        .env(PATH, path);
    command
}

fn contend_and_reopen(test: &str, kill: bool) {
    let path = unique_path("directory-process-custody");
    let mut owner = Owner(
        child(test, &path, "owner")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let stdout = owner.0.stdout.take().unwrap();
    let (send, receive) = mpsc::channel();
    let drain = std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            let line = line.unwrap();
            if let Some(revision) = line.split_once(READY).map(|(_, revision)| revision) {
                let _ = send.send(revision.parse::<u64>().unwrap());
            }
        }
    });
    let revision = receive
        .recv_timeout(Duration::from_secs(60))
        .expect("owner committed and holds the Directory");
    let Err(WorthQueryDirectoryOpenDenial::Home(refused)) = Directory::open(&path, false) else {
        panic!("competing process must refuse at the Home boundary");
    };
    assert_eq!(
        refused
            .physical_refusal()
            .expect("physical opening refusal")
            .kind(),
        ApplicationHomePhysicalRefusalKind::MutationOwnerContended
    );
    drop(refused);

    owner.finish(kill);
    drain.join().unwrap();

    let reader = child(test, &path, "reader")
        .env(REVISION, revision.to_string())
        .output()
        .unwrap();
    assert!(
        reader.status.success()
            && String::from_utf8_lossy(&reader.stdout).contains("1 passed; 0 failed"),
        "reopen in a fresh process: {reader:?}"
    );
}

struct Owner(Child);

impl Owner {
    fn finish(&mut self, kill: bool) {
        if kill {
            self.0.kill().unwrap();
        } else {
            drop(self.0.stdin.take().unwrap());
        }
        let status = self.0.wait().unwrap();
        if kill {
            assert!(!status.success(), "{status:?}");
            #[cfg(unix)]
            {
                use std::os::unix::process::ExitStatusExt;
                assert_eq!(status.signal(), Some(9), "{status:?}");
            }
        } else {
            assert!(status.success(), "{status:?}");
        }
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        if !matches!(self.0.try_wait(), Ok(Some(_))) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

fn hold_and_close() {
    let path = std::env::var_os(PATH).unwrap();
    let directory = Directory::open(Path::new(&path), true).unwrap();
    {
        let session = directory.session();
        let commit = session.run_with_key(put(PAYLOAD), &1).unwrap();
        println!("{READY}{}", commit.revision().ordinal());
        std::io::stdout().flush().unwrap();
        assert_eq!(
            std::io::stdin()
                .lock()
                .read_line(&mut String::new())
                .unwrap(),
            0
        );
        assert_eq!(
            session.read::<ReadBytes>(&ENTRY, &()).unwrap().as_slice(),
            PAYLOAD
        );
    }
    directory.close();
}

fn read_after_exit() {
    let path = std::env::var_os(PATH).unwrap();
    let expected: u64 = std::env::var(REVISION).unwrap().parse().unwrap();
    let directory = Directory::open(Path::new(&path), false).unwrap();
    {
        let session = directory.session();
        let pin = session.pin_snapshot().unwrap();
        assert_eq!(pin.selected_commit().ordinal(), expected);
        assert_eq!(
            pin.read::<ReadBytes>(&ENTRY, &()).unwrap().as_slice(),
            PAYLOAD
        );
    }
    directory.close();
}
