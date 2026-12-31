//! Synchronous directory calls and controlled lock and damage interleavings.
//! An existing open of a cleanly closed home writes nothing, and closing it
//! unchanged writes nothing; a torn tail is repaired under a reservation.
use super::{
    append_incompatible_record, claim, damage_checkpoint, fs, image, in_directory, only_file, open,
    CreateOnly, Drive, ExistingOnly, Home, HomeId, Path, HOME,
};

const OPERATIONS: &str = "
    start existing claim existing create lock existing reset
    create existing create close wrong create existing seal existing existing
    close torn existing seal checkpoint existing reset create close wal existing
";

fn attempt(path: &Path, op: &str, held: &mut Option<Home<Drive>>) -> &'static str {
    let mode = if op == "create" {
        CreateOnly
    } else {
        ExistingOnly
    };
    let id = if op == "wrong" {
        HomeId::from_bytes([9; 16])
    } else {
        HOME
    };
    match open(path, mode, id) {
        Ok((home, report)) => {
            *held = Some(home);
            if report.created {
                "created"
            } else {
                "opened"
            }
        }
        Err(error) => match error.spec().code {
            "STORE_NOT_FOUND" => "missing",
            "STORE_DIRECTORY_OCCUPIED" => "occupied",
            "STORE_FOREIGN_HOME" => "foreign",
            "STORE_WRITER_LOCKED" => "locked",
            "STORE_CORRUPT" | "REL_VALUE" => "incompatible",
            _ => panic!("unexpected refusal: {error}"),
        },
    }
}

#[test]
fn explicit_open_trace_matches_the_store_model() {
    const COMMITTED: &str = include_str!("../../../../../proofs/quint/store/directory.itf.json");
    in_directory("trace", |path| {
        let mut held: Option<Home<Drive>> = None;
        let mut lock = None;
        let mut states = Vec::new();
        for op in OPERATIONS.split_whitespace() {
            let before = image(path);
            let answer = match op {
                "start" => "start",
                "claim" => {
                    lock = Some(claim(path));
                    "claimed"
                }
                "lock" => {
                    lock.as_ref().unwrap().try_lock().unwrap();
                    "acquired"
                }
                "reset" => {
                    drop(lock.take());
                    fs::remove_dir_all(path).unwrap();
                    "reset"
                }
                "checkpoint" => {
                    damage_checkpoint(path);
                    "damaged"
                }
                "wal" => {
                    append_incompatible_record(path);
                    "damaged"
                }
                "seal" => {
                    held.take().unwrap().close().unwrap();
                    "sealed"
                }
                "torn" => {
                    let wal = only_file(path, "wal", "");
                    let mut bytes = fs::read(&wal).unwrap();
                    bytes.extend_from_slice(&[0xA5; 7]);
                    fs::write(wal, bytes).unwrap();
                    "damaged"
                }
                "close" => {
                    drop(held.take());
                    "closed"
                }
                _ => attempt(path, op, &mut held),
            };
            let changed = image(path) != before;
            states.push(format!(
                r#"    {{ "op": "{op}", "answer": "{answer}", "changed": {changed} }}"#
            ));
        }
        let trace = format!("{{\n  \"#meta\": {{ \"format\": \"ITF\" }},\n  \"vars\": [\"op\", \"answer\", \"changed\"],\n  \"states\": [\n{}\n  ]\n}}\n", states.join(",\n"));
        if std::env::var_os("WORTH_BLESS_TRACES").is_some() {
            fs::write(
                concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../proofs/quint/store/directory.itf.json"
                ),
                trace,
            )
            .unwrap();
        } else {
            assert_eq!(trace, COMMITTED);
        }
    });
}
