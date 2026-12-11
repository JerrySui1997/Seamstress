pub(crate) mod disposal;
mod reply;
pub use reply::{ReplyDisconnected, ReplySender, SharedReply, reply_channel};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    sync::mpsc::Receiver,
};
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Session {
    pub api_version: u32,
    pub address: std::net::SocketAddr,
    pub token: String,
    pub workspace: PathBuf,
    #[serde(default)]
    pub owner_pid: Option<u32>,
}

#[cfg(windows)]
fn owner_exited(pid: Option<u32>) -> bool {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut std::ffi::c_void;
        fn GetExitCodeProcess(handle: *mut std::ffi::c_void, code: *mut u32) -> i32;
        fn CloseHandle(handle: *mut std::ffi::c_void) -> i32;
        fn GetLastError() -> u32;
    }
    let Some(pid) = pid else {
        return false;
    };
    if pid == 0 {
        return false;
    }
    // Query only. Permission failure or PID reuse keeps the existing session protected.
    unsafe {
        let handle = OpenProcess(0x1000, 0, pid);
        if handle.is_null() {
            return GetLastError() == 87;
        }
        let mut code = 259;
        let queried = GetExitCodeProcess(handle, &mut code) != 0;
        CloseHandle(handle);
        queried && code != 259
    }
}
#[cfg(not(windows))]
fn owner_exited(_pid: Option<u32>) -> bool {
    false
}
pub struct Request {
    pub prepared_identity: Option<crate::session::PreparedIdentity>,
    pub method: String,
    pub params: Value,
    pub reply: ReplySender,
    pub expires_at: std::time::Instant,
}
impl Request {
    pub(crate) fn prepare_disposal(&mut self) -> Result<disposal::Completion, String> {
        let identity = self
            .prepared_identity
            .as_mut()
            .ok_or("Transport identity is required")?;
        let (ticket, complete) = disposal::Ticket::incoming()?;
        identity.disposal = Some(ticket);
        Ok(complete)
    }
    pub(crate) fn discard_params(&mut self) {
        let params = self.params.take();
        if let Some(ticket) = self
            .prepared_identity
            .as_mut()
            .and_then(|identity| identity.disposal.take())
        {
            ticket.params(params);
        }
        // Explicit Rust convenience requests retain caller-owned destruction.
    }
    pub(crate) fn take_worker_params(&mut self) -> disposal::WorkerParams {
        disposal::WorkerParams {
            value: self.params.take(),
            ticket: self
                .prepared_identity
                .as_mut()
                .and_then(|identity| identity.disposal.take()),
        }
    }
    pub fn is_current(&self) -> bool {
        std::time::Instant::now() < self.expires_at
    }
}
impl Drop for Request {
    fn drop(&mut self) {
        self.discard_params();
    }
}
type RequestWake = Arc<std::sync::OnceLock<Box<dyn Fn() + Send + Sync>>>;

pub struct Bridge {
    pub session: Session,
    pub requests: Receiver<Request>,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
    pub(crate) session_file: PathBuf,
    request_wake: RequestWake,
}
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};
fn read_message(stream: &mut TcpStream) -> Result<Value, String> {
    let mut reader = BufReader::new(stream.take(4_000_001));
    let mut bytes = vec![];
    reader
        .read_until(b'\n', &mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > 4_000_000 || bytes.last() != Some(&b'\n') {
        return Err("Message exceeds limit or is incomplete".into());
    }
    serde_json::from_slice(&bytes).map_err(|e| e.to_string())
}
fn write_message(stream: &mut TcpStream, value: &impl Serialize) -> Result<(), String> {
    let bytes = encode_message(value)?;
    stream.write_all(&bytes).map_err(|e| e.to_string())
}
fn encode_message(value: &impl Serialize) -> Result<Vec<u8>, String> {
    struct WireBuffer(Vec<u8>);
    impl Write for WireBuffer {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            if self.0.len().saturating_add(bytes.len()) > 3_999_999 {
                return Err(std::io::Error::other("Response exceeds wire limit"));
            }
            self.0.extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    // This existing transport bucket is separate from preparation scratch.
    // Serialize the shared reply by reference into one bounded connection buffer.
    let mut output = WireBuffer(Vec::with_capacity(4_000_000));
    serde_json::to_writer(&mut output, value).map_err(|error| error.to_string())?;
    output.0.push(b'\n');
    Ok(output.0)
}
impl Bridge {
    pub(crate) fn wake_on_request<F>(&self, make_callback: impl FnOnce() -> F)
    where
        F: Fn() + Send + Sync + 'static,
    {
        self.request_wake.get_or_init(|| Box::new(make_callback()));
    }

    pub fn start(workspace: &Path, session_file: &Path) -> Result<Self, String> {
        let workspace = workspace.canonicalize().map_err(|e| e.to_string())?;
        if session_file.exists() {
            let bytes = std::fs::read(session_file).map_err(|e| e.to_string())?;
            let previous: Session=serde_json::from_slice(&bytes).map_err(|_| "Existing session file is unrecognized. Preserve it and choose --session with a new filename.")?;
            if previous.api_version != 1
                || !previous.address.ip().is_loopback()
                || previous.token.len() != 64
                || previous.workspace != workspace
            {
                return Err("Existing session belongs to a different workspace or format. Choose --session with a new filename.".into());
            }
            match TcpStream::connect_timeout(&previous.address, Duration::from_secs(2)) {
                Err(error)
                    if error.kind() == std::io::ErrorKind::ConnectionRefused
                        || owner_exited(previous.owner_pid) =>
                {
                    // Definite refusal or a confirmed exited owner. Never replace an ambiguous live session.
                    if std::fs::read(session_file).map_err(|e| e.to_string())? != bytes {
                        return Err("Session changed during startup; retry".into());
                    }
                    let stamp = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_err(|e| e.to_string())?
                        .as_nanos();
                    let archive = session_file.with_extension(format!("abandoned-{stamp}.json"));
                    std::fs::rename(session_file, archive).map_err(|e| e.to_string())?;
                }
                other => {
                    return Err(format!(
                        "This session may still be active ({other:?}). Keep it open or choose a new --session filename."
                    ));
                }
            }
        }
        let listener =
            TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).map_err(|e| e.to_string())?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
        let session = Session {
            api_version: 1,
            address: listener.local_addr().map_err(|e| e.to_string())?,
            token: bytes.iter().map(|v| format!("{v:02x}")).collect(),
            workspace,
            owner_pid: Some(std::process::id()),
        };
        let mut file = std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(session_file)
            .map_err(|e| format!("Choose a fresh session filename: {e}"))?;
        file.write_all(&serde_json::to_vec(&session).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let (tx, requests) = mpsc::channel();
        let token = session.token.clone();
        let request_wake: RequestWake = Default::default();
        let notify = request_wake.clone();
        let handle = std::thread::spawn(move || {
            // A deferred GPU observation must not prevent other clients querying
            // status or cancelling work. Only the owner consumes authored requests.
            let mut connections: Vec<std::thread::JoinHandle<()>> = Vec::new();
            while !flag.load(Ordering::Relaxed) {
                for index in (0..connections.len()).rev() {
                    if connections[index].is_finished() {
                        let _ = connections.swap_remove(index).join();
                    }
                }
                match listener.accept() {
                    Ok((mut stream, peer)) => {
                        if connections.len() >= 16 || !peer.ip().is_loopback() {
                            continue;
                        }
                        let token = token.clone();
                        let tx = tx.clone();
                        let closing = flag.clone();
                        let notify = notify.clone();
                        connections.push(std::thread::spawn(move || {
                            // Windows accepted sockets inherit the listener's non-blocking mode.
                            // Request parsing needs blocking reads with a bounded timeout.
                            if stream.set_nonblocking(false).is_err() {
                                return;
                            }
                            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                            let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
                            let mut disposal_completion = None;
                            let result = (|| {
                                let mut request = read_message(&mut stream)?;
                                let supplied = request["token"].as_str().unwrap_or("");
                                if supplied.len() != token.len()
                                    || supplied
                                        .bytes()
                                        .zip(token.bytes())
                                        .fold(0u8, |acc, (a, b)| acc | (a ^ b))
                                        != 0
                                {
                                    return Err("Invalid local session token".to_string());
                                }
                                let method = request["method"]
                                    .as_str()
                                    .ok_or("Missing method")?
                                    .to_string();
                                if std::env::var_os("TEXTURE_WORKSHOP_TRACE").is_some() {
                                    eprintln!("Bridge request: {method}");
                                }
                                let params = request
                                    .get_mut("params")
                                    .map(Value::take)
                                    .unwrap_or(serde_json::json!({}));
                                let prepared_identity =
                                    Some(crate::session::EditorSession::prepared_request_identity(
                                        &method, &params,
                                    )?);
                                let (reply, rx) = reply_channel();
                                let mut incoming = Request {
                                    prepared_identity,
                                    method,
                                    params,
                                    reply,
                                    expires_at: std::time::Instant::now() + Duration::from_secs(9),
                                };
                                disposal_completion = Some(incoming.prepare_disposal()?);
                                tx.send(incoming).map_err(|_| "Editor closed".to_string())?;
                                if let Some(wake) = notify.get() {
                                    wake();
                                }
                                let deadline = std::time::Instant::now() + Duration::from_secs(10);
                                loop {
                                    if closing.load(Ordering::Relaxed) {
                                        return Err("Editor closed".into());
                                    }
                                    let remaining = deadline
                                        .saturating_duration_since(std::time::Instant::now());
                                    if remaining.is_zero() {
                                        return Err("Editor did not answer in time".into());
                                    }
                                    match rx.recv_timeout(remaining.min(Duration::from_millis(20)))
                                    {
                                        Ok(result) => return Ok(result),
                                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                                        Err(mpsc::RecvTimeoutError::Disconnected) => {
                                            return Err("Editor closed".into());
                                        }
                                    }
                                }
                            })();
                            let value =
                                result.unwrap_or_else(|error| SharedReply::from_owned(Err(error)));
                            let sent = write_message(&mut stream, &value);
                            if std::env::var_os("TEXTURE_WORKSHOP_TRACE").is_some() {
                                eprintln!(
                                    "Bridge response: ok={} sent={sent:?}",
                                    value.error().is_none()
                                );
                            }
                            if let Some(complete) = disposal_completion {
                                complete.wait();
                            }
                        }));
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(10))
                    }
                    Err(_) => break,
                }
            }
            for connection in connections {
                let _ = connection.join();
            }
        });
        Ok(Self {
            session,
            requests,
            stop,
            handle: Some(handle),
            session_file: session_file.into(),
            request_wake,
        })
    }
}
impl Drop for Bridge {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            // Closing transports may still have an expired request in the owner
            // mailbox. Return those nodes while their threads await disposal.
            while !handle.is_finished() {
                while let Ok(request) = self.requests.try_recv() {
                    drop(request);
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            let _ = handle.join();
        }
        if std::fs::read(&self.session_file)
            .ok()
            .and_then(|b| serde_json::from_slice::<Session>(&b).ok())
            .is_some_and(|s| s.token == self.session.token)
        {
            let _ = std::fs::remove_file(&self.session_file);
        }
    }
}
pub fn call(session_file: &Path, method: &str, params: Value) -> Result<Value, String> {
    call_with_timeout(session_file, method, params, Duration::from_secs(15))
}

/// Bound the complete client RPC, rather than restarting a timeout for each read.
pub fn call_with_timeout(
    session_file: &Path,
    method: &str,
    params: Value,
    timeout: Duration,
) -> Result<Value, String> {
    let deadline = std::time::Instant::now()
        .checked_add(timeout)
        .ok_or("Local editor request deadline is too large")?;
    let remaining = || {
        deadline
            .checked_duration_since(std::time::Instant::now())
            .filter(|duration| !duration.is_zero())
            .ok_or_else(|| "Local editor request deadline exceeded".to_string())
    };
    remaining()?;
    let session: Session =
        serde_json::from_slice(&std::fs::read(session_file).map_err(|e| {
            format!("Open the desktop application and select its session file: {e}")
        })?)
        .map_err(|e| e.to_string())?;
    if !session.address.ip().is_loopback() {
        return Err("Agent sessions must use a loopback address".into());
    }
    if session.api_version != 1 || session.token.len() != 64 {
        return Err("Invalid or unsupported local session".into());
    }
    let mut stream =
        TcpStream::connect_timeout(&session.address, remaining()?.min(Duration::from_secs(2)))
            .map_err(|e| remaining().err().unwrap_or_else(|| e.to_string()))?;
    stream.set_nonblocking(true).map_err(|e| e.to_string())?;
    let mut request = serde_json::to_vec(
        &serde_json::json!({"token":session.token,"method":method,"params":params}),
    )
    .map_err(|e| e.to_string())?;
    request.push(b'\n');
    if request.len() > 4_000_000 {
        return Err("Message exceeds limit".into());
    }
    let pause = || -> Result<(), String> {
        std::thread::sleep(remaining()?.min(Duration::from_millis(2)));
        Ok(())
    };
    let mut written = 0;
    while written < request.len() {
        remaining()?;
        match stream.write(&request[written..]) {
            Ok(0) => return Err("Editor connection closed during request".into()),
            Ok(count) => written += count,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => pause()?,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error.to_string()),
        }
    }
    let mut bytes = Vec::new();
    let mut buffer = [0; 8192];
    loop {
        remaining()?;
        match stream.read(&mut buffer) {
            Ok(0) => return Err("Editor connection closed before a complete response".into()),
            Ok(count) => {
                let end = buffer[..count]
                    .iter()
                    .position(|&byte| byte == b'\n')
                    .map(|index| index + 1)
                    .unwrap_or(count);
                if bytes.len() + end > 4_000_000 {
                    return Err("Message exceeds limit".into());
                }
                bytes.extend_from_slice(&buffer[..end]);
                if bytes.last() == Some(&b'\n') {
                    break;
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => pause()?,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error.to_string()),
        }
    }
    remaining()?;
    let response: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    if response["ok"] == true {
        Ok(response["result"].clone())
    } else {
        Err(response["error"]
            .as_str()
            .unwrap_or("Invalid editor response")
            .into())
    }
}
pub fn resolve_path(root: &Path, text: &str, existing: bool) -> Result<PathBuf, String> {
    let root = root.canonicalize().map_err(|e| e.to_string())?;
    let path = root.join(text);
    if existing {
        let path = path.canonicalize().map_err(|e| e.to_string())?;
        if !path.starts_with(&root) {
            return Err("Path escapes the active workspace".into());
        }
        Ok(path)
    } else {
        if path.exists() {
            return Err("Choose a new output filename; existing files are preserved".into());
        }
        let parent = path
            .parent()
            .ok_or("Missing output directory")?
            .canonicalize()
            .map_err(|e| e.to_string())?;
        if !parent.starts_with(&root) {
            return Err("Output path escapes the active workspace".into());
        }
        let name = path.file_name().ok_or("Missing output filename")?;
        Ok(parent.join(name))
    }
}

#[cfg(test)]
mod shared_reply_wire_tests {
    use super::*;
    #[test]
    fn shared_wire_envelope_borrows_nested_receipts_and_keeps_exact_buffer_bound() {
        let receipt = SharedReply::from_owned(Ok(serde_json::json!({"data":"x".repeat(100_000)})));
        let status = SharedReply::status(
            serde_json::json!({"state":"complete","receipt_available":true}),
            Some(receipt.clone()),
            crate::asset::stabilization::control::ScratchBudget::default()
                .reserve(1024)
                .unwrap(),
            1024,
        )
        .unwrap();
        let bytes = encode_message(&status).unwrap();
        assert_eq!(bytes.capacity(), 4_000_000);
        assert_eq!(bytes.last(), Some(&b'\n'));
        let value: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(value["ok"], true);
        assert_eq!(
            value["result"]["result"],
            *receipt.success_fields().unwrap()
        );
        let error = SharedReply::from_owned(Err("conflict".into()));
        let bytes = encode_message(&error).unwrap();
        let value: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(
            value,
            serde_json::json!({"ok":false,"error":"conflict","error_code":crate::cli::error_code("conflict")})
        );
        let too_large = SharedReply::from_owned(Ok(Value::String("x".repeat(4_000_000))));
        assert!(
            encode_message(&too_large)
                .unwrap_err()
                .contains("wire limit")
        );
    }
}

#[cfg(test)]
mod incoming_retirement_tests {
    use super::*;
    #[test]
    fn transport_disposal_keeps_sixteen_slots_until_cleanup_then_recovers() {
        let root = std::env::temp_dir().join(format!(
            "tw-disposal-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&root).unwrap();
        let path = root.join("session.json");
        let bridge = Bridge::start(&root, &path).unwrap();
        let gate = crate::acceptance::DeliveryGate::default();
        let mut held = gate.arm();
        disposal::Ticket::held(gate).unwrap().params(Value::Null);
        held.wait_entered(Duration::from_secs(3)).unwrap();
        let mut clients = Vec::new();
        for _ in 0..16 {
            let path = path.clone();
            clients.push(std::thread::spawn(move || {
                call(
                    &path,
                    "capabilities.get",
                    serde_json::json!({"payload":"x".repeat(100000)}),
                )
            }));
            let request = bridge
                .requests
                .recv_timeout(Duration::from_secs(3))
                .unwrap();
            request
                .reply
                .send(Ok(serde_json::json!({"accepted":true})))
                .unwrap();
            drop(request);
        }
        for client in clients {
            assert_eq!(client.join().unwrap().unwrap()["accepted"], true);
        }
        assert!(
            call_with_timeout(
                &path,
                "capabilities.get",
                serde_json::json!({}),
                Duration::from_secs(2)
            )
            .is_err()
        );
        assert!(bridge.requests.try_recv().is_err());
        held.release();
        disposal::drain();
        // Listener reaps completed connection threads before accepting again.
        std::thread::sleep(Duration::from_millis(30));
        let client_path = path.clone();
        let fresh = std::thread::spawn(move || {
            call(&client_path, "capabilities.get", serde_json::json!({}))
        });
        let request = bridge
            .requests
            .recv_timeout(Duration::from_secs(3))
            .unwrap();
        request
            .reply
            .send(Ok(serde_json::json!({"fresh":true})))
            .unwrap();
        drop(request);
        assert_eq!(fresh.join().unwrap().unwrap()["fresh"], true);
        // A queued request whose client disconnects must also retire on close.
        let mut stream = TcpStream::connect(bridge.session.address).unwrap();
        let message = serde_json::json!({"token":bridge.session.token,"method":"capabilities.get","params":{"payload":"y".repeat(100000)}});
        stream
            .write_all(&serde_json::to_vec(&message).unwrap())
            .unwrap();
        stream.write_all(b"\n").unwrap();
        let queued = bridge
            .requests
            .recv_timeout(Duration::from_secs(3))
            .unwrap();
        drop(stream);
        let (sender, receiver) = mpsc::channel();
        sender.send(queued).unwrap();
        drop(sender);
        let mut bridge = bridge;
        bridge.requests = receiver;
        drop(bridge);
        assert!(!path.exists());
        std::fs::remove_dir(&root).unwrap();
    }
}
