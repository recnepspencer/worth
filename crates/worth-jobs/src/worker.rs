//! Private pipe to loopback custody. One assignment is one ledger attempt.
//! A failed attempt leaves retry and upload reclamation to the Home.
use crate::{
    family_custody::encode_result, Error, JobBlob, JobCompletion, JobCompletionReceipt,
    JobDownload, JobHeartbeat, JobInput, JobProgress, LeasedJob, ValueOf, WorthJob, COMPLETE_PATH,
    DOWNLOAD_PATH, HEARTBEAT_PATH, UPLOAD_PATH,
};
use std::{
    io::{self, BufRead, Read, Write},
    net::{SocketAddr, TcpStream},
    sync::{mpsc, Arc, Mutex},
    time::Duration,
};
use worth_query_decl::lowering::{FamilyAnswer, FamilyPart, PartKey, QuestionOf, WorthRow};
use worth_value::{decode_admitted, encode_column, DecodeBudget, RawBytes};

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;
type Part<J> = <<J as WorthJob>::Answer as FamilyAnswer>::Part;
const MAX_FRAME: usize = 1 << 20;

#[derive(worth_query_decl::WorthBinaryValue)]
#[worth(name = "worth.jobs.assignment")]
struct Assignment {
    lease: RawBytes,
    question: RawBytes,
    blobs: Vec<JobInput>,
    answer: RawBytes,
    job: [u8; 32],
    origin: u64,
    generation: u64,
    ttl: u64,
}

impl<J: WorthJob> LeasedJob<J> {
    /// A length-prefixed private-pipe frame for [serve]. Never log the lease.
    pub fn frame(self) -> std::result::Result<Vec<u8>, Error> {
        let (job, origin, generation, ttl) = self.delivery;
        let packet = encode_column(&Assignment {
            lease: RawBytes::try_new(self.lease.as_bytes().to_vec())?,
            question: RawBytes::try_new(encode_column(&self.question)?.into_vec())?,
            blobs: self.blobs,
            answer: RawBytes::try_new(J::Answer::ROW_NAME.as_bytes().to_vec())?,
            job,
            origin,
            generation,
            ttl,
        })?;
        let len = packet.as_bytes().len();
        if len > MAX_FRAME {
            return Err(Error::BodyTooLarge);
        }
        let mut frame = u32::try_from(len)
            .map_err(|_| Error::BodyTooLarge)?
            .to_be_bytes()
            .to_vec();
        frame.extend(packet.as_bytes());
        Ok(frame)
    }
}

/// Run a worker process with a loopback address as its first argument.
/// Feed [LeasedJob::frame]s on stdin. EOF drains the current assignment.
/// The host handles retries. Only identical completion bytes may be resent.
pub fn serve<J: WorthJob>(mut run: impl FnMut(&mut WorkerJob<J>) -> Result<ValueOf<J>>) -> Result {
    let address: SocketAddr = std::env::args()
        .nth(1)
        .ok_or("missing custody address")?
        .parse()?;
    if !address.ip().is_loopback() {
        return Err("custody address must be loopback".into());
    }
    let mut input = io::stdin().lock();
    let mut failed = false;
    while !input.fill_buf()?.is_empty() {
        let mut size = [0; 4];
        input.read_exact(&mut size)?;
        let length = usize::try_from(u32::from_be_bytes(size))?;
        if length > MAX_FRAME {
            return Err(Error::BodyTooLarge.into());
        }
        let mut bytes = vec![0; length];
        input.read_exact(&mut bytes)?;
        let packet = decode_admitted(&bytes, DecodeBudget::STORED)?;
        if let Err(error) = execute(address, packet, &mut run) {
            writeln!(io::stderr(), "job attempt stopped: {error}")?;
            failed = true;
        }
    }
    if failed {
        return Err("one or more attempts stopped".into());
    }
    Ok(())
}

/// Inputs and output custody for the duration of one worker call.
pub struct WorkerJob<'a, J: WorthJob> {
    id: crate::JobId,
    attempt: u64,
    question: QuestionOf<J::Answer>,
    inputs: Vec<JobInput>,
    custody: &'a Mutex<Custody>,
    parts: Vec<(u64, Vec<u8>)>,
    bytes: u64,
}

struct Custody {
    address: SocketAddr,
    lease: RawBytes,
    state: Attempt,
}

#[derive(PartialEq)]
enum Attempt {
    Running,
    Cancelled,
    Lost,
}

impl Custody {
    fn heartbeat(&mut self, progress: Option<JobProgress>) -> Result {
        self.check()?;
        // A lost renewal reply may have invalidated this very lease.
        self.state = Attempt::Lost;
        let request = JobHeartbeat::Progress {
            lease: self.lease.clone(),
            progress,
        };
        let bytes = post(
            self.address,
            HEARTBEAT_PATH,
            encode_column(&request)?.as_bytes(),
        )?;
        if bytes.is_empty() {
            self.state = Attempt::Cancelled;
            return Err(Error::JobEnded.into());
        }
        self.lease = RawBytes::try_new(bytes)?;
        self.state = Attempt::Running;
        Ok(())
    }

    fn check(&self) -> Result {
        if self.state != Attempt::Running {
            return Err(Error::JobEnded.into());
        }
        Ok(())
    }

    fn acknowledge(self) -> Result {
        let ack = JobHeartbeat::CancelAck { lease: self.lease };
        post(
            self.address,
            HEARTBEAT_PATH,
            encode_column(&ack)?.as_bytes(),
        )?;
        Ok(())
    }
}

impl<J: WorthJob> WorkerJob<'_, J> {
    /// Stable across retries. This identifier grants no access.
    pub fn id(&self) -> crate::JobId {
        self.id
    }
    /// The ledger generation of this assignment.
    pub fn attempt(&self) -> u64 {
        self.attempt
    }
    /// Current lease expiry, including renewals by the heartbeat thread.
    pub fn renewal_deadline(&self) -> Result<worth_query_decl::Timestamp> {
        let held = self.custody.lock().map_err(|_| Error::JobEnded)?;
        held.check()?;
        Ok(crate::lease::renewal_deadline(held.lease.as_bytes())?)
    }
    pub fn question(&self) -> &QuestionOf<J::Answer> {
        &self.question
    }
    pub fn inputs(&self) -> &[JobInput] {
        &self.inputs
    }

    /// Report monotone progress in hundredths of a percent.
    pub fn progress(&self, basis_points: u64) -> Result {
        self.custody
            .lock()
            .map_err(|_| Error::JobEnded)?
            .heartbeat(Some(JobProgress { basis_points }))
    }

    /// Cooperative cancellation point for long computations.
    pub fn checkpoint(&self) -> Result {
        self.custody.lock().map_err(|_| Error::JobEnded)?.check()
    }

    pub fn download(&self, input: JobInput, offset: u64, length: u64) -> Result<Vec<u8>> {
        let held = self.custody.lock().map_err(|_| Error::JobEnded)?;
        held.check()?;
        let request = JobDownload {
            lease: held.lease.clone(),
            input,
            offset,
            length,
        };
        post(
            held.address,
            DOWNLOAD_PATH,
            encode_column(&request)?.as_bytes(),
        )
    }

    /// Buffer one typed slice. The host validates the exact layout at admission.
    pub fn part(
        &mut self,
        key: <Part<J> as FamilyPart>::Key,
        slice: <Part<J> as FamilyPart>::Payload,
    ) -> Result
    where
        J::Answer: FamilyAnswer,
    {
        self.checkpoint()?;
        let limits = J::LIMITS.family.ok_or(Error::InvalidConfig)?;
        let bytes = encode_column(&slice)?.into_vec();
        let len = u64::try_from(bytes.len())?;
        let total = self.bytes.checked_add(len).ok_or(Error::FamilyTooLarge)?;
        if len > limits.max_part_bytes
            || total > limits.max_bytes
            || u64::try_from(self.parts.len())? >= limits.max_parts
        {
            return Err(Error::FamilyTooLarge.into());
        }
        self.parts.push((key.coordinate(), bytes));
        self.bytes = total;
        Ok(())
    }

    fn output(&mut self, value: &ValueOf<J>) -> Result<Vec<u8>> {
        if J::LIMITS.family.is_none() {
            return Ok(encode_column(value)?.into_vec());
        }
        self.parts.sort_unstable_by_key(|(key, _)| *key);
        let mut handles = Vec::new();
        let mut rest = self.parts.as_slice();
        while !rest.is_empty() {
            let (payload, tail) = crate::family::pack_prefix(rest, J::LIMITS.max_upload_bytes)?;
            let held = self.custody.lock().map_err(|_| Error::JobEnded)?;
            held.check()?;
            let mut wire = u16::try_from(held.lease.len())?.to_be_bytes().to_vec();
            wire.extend(held.lease.as_bytes());
            wire.extend(payload);
            let bytes = post(held.address, UPLOAD_PATH, &wire)?;
            handles.push(decode_admitted::<JobBlob>(&bytes, DecodeBudget::STORED)?);
            rest = tail;
        }
        Ok(encode_result(value, handles)?)
    }
}

fn execute<J: WorthJob>(
    address: SocketAddr,
    packet: Assignment,
    run: &mut impl FnMut(&mut WorkerJob<J>) -> Result<ValueOf<J>>,
) -> Result {
    if packet.answer.as_bytes() != J::Answer::ROW_NAME.as_bytes() || packet.ttl == 0 {
        return Err(Error::InvalidConfig.into());
    }
    let mut held = Custody {
        address,
        lease: packet.lease,
        state: Attempt::Running,
    };
    let first = held.heartbeat(None);
    if held.state == Attempt::Cancelled {
        return held.acknowledge();
    }
    first?;
    let custody = Arc::new(Mutex::new(held));
    let mut job = WorkerJob {
        id: crate::JobId::from_bytes(packet.job),
        attempt: packet.generation,
        question: decode_admitted(packet.question.as_bytes(), DecodeBudget::STORED)?,
        inputs: packet.blobs,
        custody: &custody,
        parts: Vec::new(),
        bytes: 0,
    };
    let interval = Duration::from_micros((packet.ttl / 3).max(1));
    let (stop, done) = mpsc::channel::<()>();
    let state = Arc::clone(&custody);
    let timer = worth_query_ops::BackgroundWorker::spawn(
        "job heartbeat",
        move || {
            while let Err(mpsc::RecvTimeoutError::Timeout) = done.recv_timeout(interval) {
                let mut held = state.lock().map_err(|_| Error::JobEnded)?;
                if held.heartbeat(None).is_err() {
                    return Err(Error::JobEnded);
                }
            }
            Ok(())
        },
        move || {
            // A closed receiver means renewal already stopped.
            let _sent = stop.send(());
        },
    )?;
    let result = run(&mut job).and_then(|value| job.output(&value));
    let renewal = timer.stop()?;
    let held = Arc::into_inner(custody)
        .ok_or(Error::JobEnded)?
        .into_inner()
        .map_err(|_| Error::JobEnded)?;
    if held.state == Attempt::Cancelled {
        return held.acknowledge();
    }
    renewal?;
    held.check()?;
    let body = encode_column(&JobCompletion {
        lease: held.lease,
        output: RawBytes::try_new(result?)?,
    })?;
    let complete = || post(address, COMPLETE_PATH, body.as_bytes());
    let response = match complete() {
        Err(error) if error.is::<io::Error>() => complete()?,
        other => other?,
    };
    let receipt = decode_admitted::<JobCompletionReceipt>(&response, DecodeBudget::STORED)?;
    if (receipt.job, receipt.origin, receipt.attempt)
        != (packet.job, packet.origin, packet.generation)
    {
        return Err("receipt for another attempt".into());
    }
    Ok(())
}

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
    stream
        .take(crate::MAX_DOWNLOAD_BYTES + 8193)
        .read_to_end(&mut response)?;
    if response.len() > usize::try_from(crate::MAX_DOWNLOAD_BYTES)? + 8192 {
        return Err("oversized job response".into());
    }
    let at = response
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or(io::ErrorKind::UnexpectedEof)
        .map_err(io::Error::from)?;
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
        return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into());
    }
    Ok(payload.to_vec())
}
