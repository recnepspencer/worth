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
    let server = WorthHttpServer::new(world.home, routes, Auth, HttpLimits::default())?;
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
        loop {
            let (mut stream, _) = listener.accept()?;
            stream.set_read_timeout(Some(Duration::from_secs(5)))?;
            let mut buffer = [0; 8192];
            let mut n = stream.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            let id = reactor.connect(None)?;
            loop {
                let mut response = Vec::new();
                let input = buffer.get(..n).ok_or("oversize")?;
                let progress = reactor.step(id, input, &mut response)?;
                assert!(progress.consumed == n || progress.closed);
                if !response.is_empty() {
                    stream.write_all(&response)?;
                    break;
                }
                n = stream.read(&mut buffer)?;
                assert_ne!(n, 0, "incomplete request");
            }
            reactor.disconnect(id);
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

#[test]
fn python_reads_pages_writes_and_preserves_full_width_integers() -> Test {
    let dir = Output::new("python")?;
    let world = open()?;
    world.balance(i64::MAX)?;
    let mut routes = actions::bank(&world)?;
    actions::wide(&mut routes, &world)?;
    routes.query::<Board, Page>("/board")?;
    routes
        .client_contract()?
        .plan(ClientTarget::Python)?
        .sync_dir(dir.0.join("client"))?;
    let mut python = python();
    python
        .current_dir(&dir.0)
        .args(["-B", "-c", include_str!("consumer.py")]);
    exercise(python, routes, world)
}

#[test]
fn strict_typescript_reads_selected_fields_and_checks_write_outcomes() -> Test {
    let dir = Output::new("ts")?;
    let world = open()?;
    let routes = actions::bank(&world)?;
    routes
        .client_contract()?
        .plan(ClientTarget::TypeScript)?
        .sync_dir(dir.0.join("client"))?;
    fs::write(dir.0.join("consumer.ts"), include_str!("consumer.ts"))?;
    fs::write(
        dir.0.join("tsconfig.json"),
        r#"{"compilerOptions":{"module":"Node16","target":"ES2022","noEmitOnError":true}}"#,
    )?;
    assert!(Command::new(if cfg!(windows) { "tsc.cmd" } else { "tsc" })
        .current_dir(&dir.0)
        .args(["--strict", "--incremental"])
        .status()
        .map_err(|e| format!("failed to run tsc: {e}"))?
        .success());
    let mut node = Command::new("node");
    node.current_dir(&dir.0).arg("consumer.js");
    exercise(node, routes, world)
}
