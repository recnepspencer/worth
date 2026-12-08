use std::io;

fn main() -> std::process::ExitCode {
    let mut stdout = io::stdout().lock();
    let mut stderr = io::stderr().lock();
    let status =
        worth_store_inspect::run_cli(std::env::args_os().skip(1), &mut stdout, &mut stderr);
    std::process::ExitCode::from(status as u8)
}
