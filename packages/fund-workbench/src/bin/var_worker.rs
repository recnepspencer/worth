//! Usage: var_worker 127.0.0.1:PORT. Feed the private pipe from serve_var.
//! Each assignment is independent, including a replacement after lease loss.
#![forbid(unsafe_code)]
use fund_workbench::{compute_monte_carlo_var, AdmissionError, Assignment, Calibration, VarRun};
use std::{
    io::{self, BufRead, Read, Write},
    net::{SocketAddr, TcpStream},
    time::Duration,
};
use worth_jobs::{
    JobBlob, JobCompletion, JobCompletionReceipt, JobDownload, JobHeartbeat, Parts, COMPLETE_PATH,
    DOWNLOAD_PATH, HEARTBEAT_PATH, UPLOAD_PATH,
};
use worth_query_decl::{decode_admitted, encode_column, DecodeBudget};
use worth_query_host::InlineBytes;

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;
const TIMEOUT: Duration = Duration::from_secs(15);

/// One binary POST per connection. Only the local custody service may see
/// the credentials. Never follow redirects or resend an ambiguous upload.
fn post(address: SocketAddr, path: &str, body: &[u8]) -> Result<Vec<u8>> {
    let mut stream = TcpStream::connect_timeout(&address, TIMEOUT)?;
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    write!(stream,"POST {path} HTTP/1.1\r\nHost: {address}\r\nContent-Type: application/octet-stream\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",body.len())?;
    stream.write_all(body)?;
    stream.shutdown(std::net::Shutdown::Write)?;
    let mut response = Vec::new();
    stream.take(65537).read_to_end(&mut response)?;
    if response.len() > 65536 {
        return Err("oversized job response".into());
    }
    let at = response
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or("missing HTTP header")?;
    let (head, rest) = response.split_at_checked(at).ok_or("bad response")?;
    let text = std::str::from_utf8(head)?;
    let status = text
        .split_whitespace()
        .nth(1)
        .ok_or("missing status")?
        .parse::<u16>()?;
    if status != 200 {
        return Err(format!("{path} returned {status}").into());
    }
    let length = text
        .lines()
        .filter_map(|l| l.split_once(':'))
        .find(|(key, _)| key.eq_ignore_ascii_case("content-length"))
        .ok_or("missing length")?
        .1
        .trim()
        .parse::<usize>()?;
    let payload = rest.get(4..).ok_or("missing payload")?;
    if length != payload.len() {
        return Err("incomplete job response".into());
    }
    Ok(payload.to_vec())
}

fn heartbeat(address: SocketAddr, lease: &mut InlineBytes) -> Result {
    let request = JobHeartbeat::Progress {
        lease: lease.clone(),
        progress: None,
    };
    let bytes = post(address, HEARTBEAT_PATH, encode_column(&request)?.as_bytes())?;
    if bytes.is_empty() {
        let ack = JobHeartbeat::CancelAck {
            lease: lease.clone(),
        };
        post(address, HEARTBEAT_PATH, encode_column(&ack)?.as_bytes())?;
        return Err("job cancelled".into());
    }
    *lease = InlineBytes::try_new(bytes)?;
    Ok(())
}

fn execute(address: SocketAddr, assignment: Assignment) -> Result {
    let Assignment {
        mut lease,
        mut question,
        input,
    } = assignment;
    heartbeat(address, &mut lease)?;
    let download = JobDownload {
        lease: lease.clone(),
        input,
        offset: 0,
        length: 257,
    };
    let bytes = post(address, DOWNLOAD_PATH, encode_column(&download)?.as_bytes())?;
    let model = decode_admitted::<Calibration>(&bytes, DecodeBudget::STORED)?;
    if question.model != model {
        return Err("calibration mismatch".into());
    }
    question.model = model;
    let mut charged = 0;
    let answer = compute_monte_carlo_var(&question.input()?, |units| -> Result {
        charged += units;
        if charged >= 4096 || units == 0 {
            heartbeat(address, &mut lease)?;
            charged = 0;
        }
        Ok(())
    })
    .map_err(|failure| -> Box<dyn std::error::Error> {
        match failure {
            AdmissionError::Refused(error) => Box::new(error),
            AdmissionError::Stopped(error) => error,
        }
    })?;
    let mut handles = Vec::new();
    for chunk in answer.slices.chunks(256) {
        heartbeat(address, &mut lease)?;
        let entries: Vec<_> = chunk
            .iter()
            .map(|s| ((s.horizon_days, s.quantile_bucket), *s))
            .collect();
        let mut wire = u16::try_from(lease.len())?.to_be_bytes().to_vec();
        wire.extend(lease.as_bytes());
        wire.extend(Parts::<VarRun>::pack(&entries)?);
        let bytes = post(address, UPLOAD_PATH, &wire)?;
        handles.push(decode_admitted::<JobBlob>(&bytes, DecodeBudget::STORED)?);
    }
    let output = InlineBytes::try_new(Parts::<VarRun>::new(handles).encode(&answer.summary)?)?;
    let body = encode_column(&JobCompletion { lease, output })?;
    let response = post(address, COMPLETE_PATH, body.as_bytes())?;
    let receipt = decode_admitted::<JobCompletionReceipt>(&response, DecodeBudget::STORED)?;
    if receipt.job != input.job {
        return Err("receipt for another job".into());
    }
    Ok(())
}

fn main() -> Result {
    let address = std::env::args()
        .nth(1)
        .ok_or("expected loopback address")?
        .parse::<SocketAddr>()?;
    if !address.ip().is_loopback() {
        return Err("use a local custody endpoint".into());
    }
    let mut input = io::stdin().lock();
    let mut failed = false;
    while !input.fill_buf()?.is_empty() {
        let mut size = [0; 4];
        input.read_exact(&mut size)?;
        let length = usize::try_from(u32::from_be_bytes(size))?;
        if length > 16384 {
            return Err("oversized assignment".into());
        }
        let mut bytes = vec![0; length];
        input.read_exact(&mut bytes)?;
        let assignment = decode_admitted(&bytes, DecodeBudget::STORED)?;
        if let Err(error) = execute(address, assignment) {
            writeln!(io::stderr(), "VaR attempt stopped: {error}")?;
            failed = true;
        }
    }
    if failed {
        return Err("one or more attempts stopped".into());
    }
    Ok(())
}
