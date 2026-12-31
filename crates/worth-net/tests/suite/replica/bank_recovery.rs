use super::*;
use bank_program::{AttachDocument, BankOp, RatesHook, Update};
use std::{
    env, fs,
    io::{Read, Write},
    path::Path,
    process::{ChildStderr, ChildStdin, Command, Stdio},
};
use worth_query_decl::{Ability, BoundedVec, EntityRef, InlineBytes};
use worth_query_host::KeyProvider;
use worth_query_host::{GrantTarget, Run, SnapshotRead, MAIN};
use worth_query_open::DirectoryMode;
use worth_query_open::{LocalKmsProvider, ManualClock};
use worth_query_ops::{encode_column, OpsSessionExt};

pub(super) fn changes(w: &World) -> Test {
    w.home.govern(|tx| {
        tx.grant(&Grant::allow(
            worth_query_host::grant_named(b"branch"),
            w.author,
            Rights::of(&[Ability::Read, Ability::Fork, Ability::Merge, Ability::Write]),
            GrantTarget::Branch(MAIN),
        ))
    })?;
    let session = w.home.session(w.author)?;
    let feature = session.branches().create("deposit")?;
    session.branches().switch(feature)?;
    session
        .act(Run::fresh(Update {
            scope: None,
            ops: BoundedVec::new(vec![BankOp::SetBalance {
                account: w.row,
                balance: 85,
            }])?,
        }))?
        .executed()?;
    session.branches().switch(MAIN)?;
    session.branches().merge_branch(feature, None, None)?;
    let mut upload = session.upload_blob()?;
    upload.push(&[42; 65536])?;
    let ticket = upload.commit()?;
    let attachment = EntityRef::new(
        session
            .act(Run::fresh(Update {
                scope: None,
                ops: BoundedVec::new(vec![BankOp::InsertAttachment])?,
            }))?
            .executed()?
            .0
            .into_iter()
            .next()
            .ok_or("missing attachment")?,
    )?;
    session
        .act(Run::fresh(AttachDocument {
            attachment,
            staged_bytes: InlineBytes::new(encode_column(&ticket)?.into_vec())?,
        }))?
        .executed()?;
    session
        .act(Run::fresh(Update {
            scope: None,
            ops: BoundedVec::new(vec![BankOp::DeleteAttachment { attachment }])?,
        }))?
        .executed()?;
    w.home.govern(|tx| {
        tx.revoke(
            GrantTarget::Scope(SCOPE),
            worth_query_host::grant_named(b"view"),
        )
    })?;
    assert!(w.home.session(w.reader)?.pin()?.view(w.row).is_err());
    Ok(())
}

// The test harness owns stdout. The two other pipes carry bounded TLS
// records between independent processes. Only public certificates cross.
fn send_bytes(out: &mut impl Write, bytes: &[u8]) -> Test {
    out.write_all(&u16::try_from(bytes.len())?.to_be_bytes())?;
    out.write_all(bytes)?;
    out.flush()?;
    Ok(())
}
fn receive_bytes(input: &mut impl Read) -> Test<Vec<u8>> {
    let mut length = [0; 2];
    input.read_exact(&mut length)?;
    let mut bytes = vec![0; usize::from(u16::from_be_bytes(length))];
    input.read_exact(&mut bytes)?;
    Ok(bytes)
}
fn peer(cert: Vec<u8>) -> Keys {
    Keys {
        cert: cert.into(),
        key: Vec::new(),
    }
}

fn follow(dir: &Path) -> Test {
    let mut input = std::io::stdin().lock();
    let mut output = std::io::stderr().lock();
    let client = Keys::new()?;
    send_bytes(&mut output, &client.cert)?;
    let server = peer(receive_bytes(&mut input)?);
    let verifier = receive_bytes(&mut input)?;
    let site = ReplicaSite::new(
        [3; 32],
        [4; 32],
        1,
        Operations::Replicate.ability(),
        [5; 32],
        (&server.cert, &client.cert),
    )?;
    let build = |mode| {
        worth_query_open::HomeBuilder::<Bank>::directory(
            dir.join("replica"),
            mode,
            HomeConfig::new(
                HOME,
                std::sync::Arc::new(ManualClock::new(now())),
                CursorKey::new([2; 32]),
            ),
        )
    };
    let mut prior = None;
    for mode in [DirectoryMode::CreateOnly, DirectoryMode::ExistingOnly] {
        if mode == DirectoryMode::ExistingOnly {
            assert!(build(mode).provide(RatesHook::default()).open().is_err());
        }
        let r = build(mode).open_replica(site.clone())?;
        if let Some(state) = prior {
            assert_eq!(r.status()?, state);
        }
        let mut c = Client::new(
            client.identity(&server)?,
            "localhost".try_into()?,
            verifier.clone(),
        )?;
        c.follow(&r)?;
        loop {
            let response = receive_bytes(&mut input)?;
            if response == b"end" {
                break;
            }
            let mut request = Vec::new();
            assert!(c.step(&response, &mut request, now())?.is_empty());
            send_bytes(&mut output, &request)?;
        }
        let state = r.status()?;
        assert_eq!(state.durable, state.applied);
        prior = Some(state);
        send_bytes(
            &mut output,
            &state.main_head.ok_or("no applied head")?.to_bytes(),
        )?;
        send_bytes(&mut output, &c.replica_executions().to_be_bytes())?;
    }
    Ok(())
}

struct Pipe {
    input: ChildStdin,
    output: ChildStderr,
}
impl Pipe {
    fn turn(&mut self, s: &mut Server, id: ConnectionId, bytes: &[u8]) -> Test<Vec<u8>> {
        send_bytes(&mut self.input, bytes)?;
        let request = receive_bytes(&mut self.output)?;
        let mut response = Vec::new();
        let p = s.step(id, &request, Some(&mut response))?;
        assert_eq!(p.consumed, request.len());
        Ok(response)
    }
    fn drain(&mut self, s: &mut Server, id: ConnectionId) -> Test {
        let mut response = Vec::new();
        for _ in 0..128 {
            response = self.turn(s, id, &response)?;
            if response.is_empty() {
                return Ok(());
            }
        }
        Err("replica failed to catch up".into())
    }
    fn finish(&mut self, w: &World, executed: u64) -> Test {
        send_bytes(&mut self.input, b"end")?;
        let pin = w.home.session(w.author)?.pin()?;
        assert_eq!(pin.view(w.row)?.balance, 85);
        assert_eq!(receive_bytes(&mut self.output)?, pin.commit().to_bytes());
        assert_eq!(receive_bytes(&mut self.output)?, executed.to_be_bytes());
        Ok(())
    }
    fn read(&mut self, s: &mut Server, id: ConnectionId, w: &World, denied: bool) -> Test {
        let clerk = w.home.session(if denied { w.reader } else { w.author })?;
        std::thread::scope(|scope| -> Test {
            let task = scope.spawn(|| clerk.replicated_row(w.row));
            let mut request = Vec::new();
            for _ in 0..250 {
                s.wait(Some(Duration::from_millis(20)))?;
                s.step(id, &[], Some(&mut request))?;
                if !request.is_empty() {
                    break;
                }
                std::thread::yield_now();
            }
            assert!(!request.is_empty());
            assert!(self.turn(s, id, &request)?.is_empty());
            let result = task.join().map_err(|_| "reader panicked")?;
            if denied {
                assert!(matches!(result, Err(ref e) if e.not_found() == Some(w.row.id())));
            } else {
                assert_eq!(result?.balance, 85);
            }
            Ok(())
        })
    }
}
#[test]
fn merged_bank_history_and_home_revocation_survive_a_cold_process() -> Test {
    const CHILD: &str = "WORTH_REPLICA_COLD_PATH";
    if let Some(path) = env::var_os(CHILD) {
        return follow(Path::new(&path));
    }
    let mut nonce = [0; 16];
    LocalKmsProvider::from_master_key([0; 32]).fill_random(&mut nonce)?;
    let dir = env::temp_dir().join(format!(
        "worth-replica-{}-{:032x}",
        std::process::id(),
        u128::from_le_bytes(nonce)
    ));
    fs::create_dir(&dir)?;
    let mut child=Command::new(env::current_exe()?)
        .env(CHILD,&dir)
        .arg("--exact")
        .arg("suite::replica::bank_recovery::merged_bank_history_and_home_revocation_survive_a_cold_process")
        .stdin(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    let mut pipe = Pipe {
        input: child.stdin.take().ok_or("no input")?,
        output: child.stderr.take().ok_or("no output")?,
    };
    let w = World::new()?;
    let server = Keys::new()?;
    let client = peer(receive_bytes(&mut pipe.output)?);
    let site = site(&w, &server, &client)?;
    let mut s = w.server(&server, &client, b"reader")?;
    s.serve_replica(site.clone())?;
    send_bytes(&mut pipe.input, &server.cert)?;
    send_bytes(&mut pipe.input, &s.verifying_key())?;
    let id = s.connect()?;
    pipe.drain(&mut s, id)?;
    changes(&w)?;
    pipe.drain(&mut s, id)?;
    worth_query_ops::OpsHome::new(&w.home).checkpoint()?;
    pipe.finish(&w, 0)?;
    s.disconnect(id);
    let id = s.connect()?;
    pipe.drain(&mut s, id)?;
    pipe.read(&mut s, id, &w, false)?;
    pipe.read(&mut s, id, &w, true)?;
    pipe.finish(&w, 2)?;
    assert_eq!(
        worth_query_ops::OpsHome::new(&w.home)
            .replica_source(site)?
            .released_rows(),
        2
    );
    assert!(child.wait()?.success());
    fs::remove_dir_all(dir)?;
    Ok(())
}
