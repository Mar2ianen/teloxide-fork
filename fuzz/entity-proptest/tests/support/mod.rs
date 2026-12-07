//! Shared bounded subprocess transport; response interpretation belongs to each oracle lane.

use std::{
    io::{BufReader, Read, Write},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    time::{Duration, Instant},
};

#[derive(Debug, PartialEq, Eq)]
pub enum OracleError {
    Rejected(String),
    Infrastructure(String),
}

impl From<std::io::Error> for OracleError {
    fn from(error: std::io::Error) -> Self {
        Self::Infrastructure(error.to_string())
    }
}

pub fn oracle_command() -> Result<Command, OracleError> {
    let binary = std::env::var_os("TDLIB_MARKDOWN_ORACLE").ok_or_else(|| {
        OracleError::Infrastructure(
            "TDLIB_MARKDOWN_ORACLE must point to the TDLib oracle executable".into(),
        )
    })?;
    // The test oracle is Linux-only. Limit blocked I/O and pathological parser
    // hangs.
    let mut command = Command::new("timeout");
    command.args(["-k", "1s", "15s"]).arg(binary);
    Ok(command)
}

const MAX_REQUEST: usize = 64 * 1024;
const MAX_RESPONSE: usize = 1024 * 1024;
pub const REQUESTS_PER_WORKER: usize = 4096;
// Rotate ahead of the hard timeout even when generating cases is the slow part.
pub const ROTATE_AFTER: Duration = Duration::from_secs(5);

pub struct Worker {
    child: Child,
    input: Option<ChildStdin>,
    output: BufReader<ChildStdout>,
    pub started: Instant,
}

impl Worker {
    fn start(args: &[&str]) -> Result<Self, OracleError> {
        let mut child = oracle_command()?
            .arg("--batch")
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let input = child.stdin.take();
        let output = BufReader::new(child.stdout.take().expect("piped oracle stdout"));
        Ok(Self { child, input, output, started: Instant::now() })
    }

    pub fn request(&mut self, rendered: &str) -> Result<String, OracleError> {
        // Check before allocating or writing to the pipe.
        if rendered.len() > MAX_REQUEST {
            return Err(OracleError::Infrastructure("oversized oracle request".into()));
        }
        let input = self.input.as_mut().expect("live oracle input");
        input.write_all(&(rendered.len() as u32).to_be_bytes())?;
        input.write_all(rendered.as_bytes())?;
        input.flush()?;

        let mut header = [0; 5];
        self.output.read_exact(&mut header)?;
        let size = u32::from_be_bytes(header[1..].try_into().expect("four-byte size")) as usize;
        if size > MAX_RESPONSE {
            return Err(OracleError::Infrastructure("oversized oracle response".into()));
        }
        let mut payload = vec![0; size];
        self.output.read_exact(&mut payload)?;
        let payload = String::from_utf8(payload)
            .map_err(|error| OracleError::Infrastructure(error.to_string()))?;
        match header[0] {
            0 => Ok(payload),
            1 => Err(OracleError::Rejected(payload)),
            2 => Err(OracleError::Infrastructure(payload)),
            status => Err(OracleError::Infrastructure(format!("unknown oracle status {status}"))),
        }
    }

    pub fn finish(mut self) -> Result<(), OracleError> {
        self.input.take();
        let status = self.child.wait()?;
        if status.success() {
            Ok(())
        } else {
            Err(OracleError::Infrastructure(format!("oracle worker exited with {status}")))
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.input.take();
        // Normally exits on EOF; the external deadline also bounds panic/unwind
        // cleanup.
        let _ = self.child.wait();
    }
}

pub struct Batch {
    args: &'static [&'static str],
    pub worker: Option<Worker>,
    pub remaining: usize,
}

impl Batch {
    pub fn new(args: &'static [&'static str]) -> Self {
        Self { args, worker: None, remaining: 0 }
    }

    pub fn request(&mut self, rendered: &str) -> Result<String, OracleError> {
        if self.remaining == 0
            || self.worker.as_ref().is_some_and(|worker| worker.started.elapsed() >= ROTATE_AFTER)
        {
            self.finish()?;
            self.worker = Some(Worker::start(self.args)?);
            self.remaining = REQUESTS_PER_WORKER;
        }
        self.remaining -= 1;
        self.worker.as_mut().expect("live oracle worker").request(rendered)
    }

    pub fn finish(&mut self) -> Result<(), OracleError> {
        self.remaining = 0;
        if let Some(worker) = self.worker.take() {
            worker.finish()?;
        }
        Ok(())
    }
}

