use super::*;
use std::{
    io::{self, Read, Write},
    net::{TcpListener, TcpStream},
    process::Command,
    time::Duration,
};

// Let the language's HTTP library make the request. Feed its actual bytes
// through the public plaintext reactor and return the actual HTTP reply.
pub(super) fn exercise(mut command: Command, routes: WorthHttpRouter<Bank>, world: World) -> Test {
    command.env("REGIONS", region_frames()?);
    let server = WorthHttpServer::new(world.home.clone(), routes, Auth, HttpLimits::default())?;
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let addr = listener.local_addr()?;
    let mut reactor = server.reactor()?;
    std::thread::scope(|scope| -> Test {
        let child = scope.spawn(move || -> io::Result<_> {
            let result = command.env("BANK", addr.to_string()).status();
            // EOF wakes accept even when the consumer failed before its first call.
            drop(TcpStream::connect(addr)?);
            result.map_err(|e| {
                io::Error::new(
                    e.kind(),
                    format!("failed to run {:?}: {e}", command.get_program()),
                )
            })
        });
        let mut count = 0;
        let mut delivered = false;
        let mut live: Vec<(ConnectionId, TcpStream)> = Vec::new();
        loop {
            let (mut stream, _) = listener.accept()?;
            stream.set_read_timeout(Some(Duration::from_secs(5)))?;
            let mut buffer = [0; 8192];
            let mut n = stream.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            let id = reactor.connect(None)?;
            let mut upgraded = false;
            loop {
                let mut response = Vec::new();
                let input = buffer.get(..n).ok_or("oversize")?;
                let progress = reactor.step(id, input, &mut response)?;
                assert!(progress.consumed == n || progress.closed);
                if !response.is_empty() {
                    stream.write_all(&response)?;
                    if response.starts_with(b"HTTP/1.1 101 ") {
                        upgraded = true;
                    } else if !progress.needs_step && !progress.wants_write {
                        break;
                    }
                }
                if progress.needs_step || progress.wants_write {
                    n = 0;
                    continue;
                }
                n = stream.read(&mut buffer)?;
                assert_ne!(n, 0, "incomplete request");
            }
            if upgraded {
                // Keep subscriptions open while the consumer posts a real write.
                live.push((id, stream));
            } else {
                reactor.disconnect(id);
                // The next HTTP request after the write is the consumer's
                // barrier: it has received the deltas and is listening again.
                if delivered {
                    world.home.governance().deactivate_principal(world.clerk)?;
                }
                for (peer, socket) in &mut live {
                    let update = step(&mut reactor, *peer, &[])?;
                    if !update.is_empty() {
                        socket.write_all(&update)?;
                        if delivered {
                            socket.shutdown(std::net::Shutdown::Write)?;
                        }
                    }
                }
            }
            if !upgraded && !live.is_empty() {
                delivered = true;
            }
            count += 1;
        }
        assert!(child
            .join()
            .map_err(|_| "consumer thread failed")??
            .success());
        assert!(count >= 3);
        Ok(())
    })
}

pub(super) fn python() -> Command {
    Command::new(if cfg!(windows) { "python" } else { "python3" })
}

// Both compilers check the complete package, including modules that the
// example consumer doesn't import. Each server gets an independent world.
#[test]
fn every_generated_shape_typechecks_strictly_and_round_trips() -> Test {
    for (name, target) in [
        ("ts", ClientTarget::TypeScript),
        ("python", ClientTarget::Python),
    ] {
        let dir = Output::new(name)?;
        let world = open()?;
        world.balance(i64::MAX)?;
        let mut routes = subscriptions::bank(&world, "/by-owner", "/file")?;
        records::mount_empty(&mut routes)?;
        routes.query::<Board, Page>("/board")?;
        routes.grouped::<Owners, Page>("/regions", worth_query_host::Pace::immediate())?;
        if target == ClientTarget::Python {
            // TypeScript supports wide reads and group keys, but refuses wide action inputs.
            actions::wide(&mut routes, &world)?;
        }
        routes
            .client_contract()?
            .plan(target)?
            .sync_dir(dir.0.join("client"))?;
        wire_keys::generate(&dir, target)?;
        let consumer = if target == ClientTarget::Python {
            checked_python(&dir)?
        } else {
            typescript(&dir)?
        };
        exercise(consumer, routes, world)?;
    }
    Ok(())
}

fn checked_python(dir: &Output) -> Test<Command> {
    fs::write(dir.0.join("usage.py"), include_str!("usage.py"))?;
    assert!(python()
        .current_dir(&dir.0)
        .args([
            "-B",
            "-m",
            "mypy",
            "--strict",
            "--explicit-package-bases",
            "--python-version",
            "3.10",
            "usage.py",
            "client",
            "awkward"
        ])
        .status()?
        .success());
    fs::write(
        dir.0.join("pyrightconfig.json"),
        r#"{"typeCheckingMode":"strict","pythonVersion":"3.10","include":["client","awkward"]}"#,
    )?;
    assert!(Command::new(if cfg!(windows) {
        "pyright.cmd"
    } else {
        "pyright"
    })
    .current_dir(&dir.0)
    .status()?
    .success());
    let mut python = python();
    python
        .current_dir(&dir.0)
        .args(["-B", "-c", include_str!("consumer.py")]);
    Ok(python)
}

fn typescript(dir: &Output) -> Test<Command> {
    fs::write(dir.0.join("consumer.ts"), include_str!("consumer.ts"))?;
    fs::write(
        dir.0.join("tsconfig.json"),
        r#"{"compilerOptions":{"module":"Node16","target":"ES2022","noEmitOnError":true,
          "erasableSyntaxOnly":true,"noUncheckedIndexedAccess":true,"exactOptionalPropertyTypes":true,
          "noUnusedParameters":true,"noFallthroughCasesInSwitch":true,"isolatedModules":true}}"#,
    )?;
    for options in [
        &[
            "--module",
            "ESNext",
            "--moduleResolution",
            "bundler",
            "--verbatimModuleSyntax",
            "--noEmit",
        ][..],
        &["--incremental"],
    ] {
        assert!(Command::new(if cfg!(windows) { "tsc.cmd" } else { "tsc" })
            .current_dir(&dir.0)
            .args(["--strict", "--noUnusedLocals"])
            .args(options)
            .status()
            .map_err(|e| format!("failed to run tsc: {e}"))?
            .success());
    }
    let mut node = Command::new("node");
    node.current_dir(&dir.0).arg("consumer.js");
    Ok(node)
}

// Insert a key before an existing group. Compare the incremental page with a
// second subscription to the same server after that commit.
fn region_frames() -> Test<String> {
    fn event(bytes: Vec<u8>) -> Test<String> {
        Ok(std::str::from_utf8(&bytes)?
            .split_once("data: ")
            .ok_or("SSE")?
            .1
            .trim()
            .to_owned())
    }
    let world = open()?;
    let session = world.home.session(world.teller)?;
    let extra = create(&session, MAIN_SCOPE, 900)?;
    let mut routes = WorthHttpRouter::new();
    routes.grouped::<Owners, Page>("/regions", worth_query_host::Pace::immediate())?;
    let server = WorthHttpServer::new(world.home.clone(), routes, Auth, HttpLimits::default())?;
    let mut reactor = server.reactor()?;
    let subscribe = request("GET", "/regions", "Accept: text/event-stream\r\n", "");
    let id = reactor.connect(None)?;
    let reset = event(step(&mut reactor, id, &subscribe)?)?;
    session
        .act::<Update, _>(worth_query_host::Run::Fresh, world.teller, None, |draft| {
            draft.set(extra, Account::REGION, i64::MIN)
        })?
        .executed()?;
    let delta = event(step(&mut reactor, id, &[])?)?;
    let fresh = reactor.connect(None)?;
    let latest = event(step(&mut reactor, fresh, &subscribe)?)?;
    Ok(serde_json::to_string(&[reset, delta, latest])?)
}
