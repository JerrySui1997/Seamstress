//! The desktop CLI owns credentials, the queue, and stored chat history.
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

const RPC_TIMEOUT: Duration = Duration::from_secs(5);
const QUEUE_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_RPC_LINE: u64 = 8 * 1024 * 1024;
const MAX_MESSAGES: usize = 30;

pub(super) enum Request {
    Refresh,
    Send(String),
}

pub(super) enum Event {
    History(Result<Snapshot, &'static str>),
    Delivered(Delivery),
}

pub(super) struct Snapshot {
    pub title: Option<String>,
    pub messages: Vec<Message>,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Delivery {
    Queued,
    NeedsOpen,
    Failed,
    Unconfirmed,
}

pub(super) struct Message {
    pub key: (String, String),
    pub assistant: bool,
    pub text: String,
}

pub(super) fn start(id: String) -> std::io::Result<(mpsc::Sender<Request>, mpsc::Receiver<Event>)> {
    let (requests, request_rx) = mpsc::channel();
    let (event_tx, events) = mpsc::channel();
    thread::Builder::new()
        .name("codex-chat".into())
        .spawn(move || {
            let Some(exe) = discover() else {
                let _ = event_tx.send(Event::History(Err(
                    "Install or update the desktop Codex CLI, then try linking again.",
                )));
                return;
            };
            let mut server = None;
            for request in request_rx {
                let event = match request {
                    Request::Refresh => {
                        let history = read_history(&exe, &mut server, &id);
                        if history.is_err() {
                            server = None;
                        }
                        Event::History(history)
                    }
                    Request::Send(prompt) => Event::Delivered(queue(&exe, &id, &prompt)),
                };
                if event_tx.send(event).is_err() {
                    break;
                }
            }
        })?;
    Ok((requests, events))
}

fn command(exe: &Path) -> Command {
    let mut command = Command::new(exe);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    command
}

#[cfg(windows)]
pub(super) fn open_link(link: &str) -> bool {
    #[link(name = "shell32", kind = "raw-dylib")]
    unsafe extern "system" {
        fn ShellExecuteW(
            window: *mut std::ffi::c_void,
            verb: *const u16,
            file: *const u16,
            parameters: *const u16,
            directory: *const u16,
            show: i32,
        ) -> isize;
    }
    use std::ptr::{null, null_mut};
    let link: Vec<_> = link.encode_utf16().chain(std::iter::once(0)).collect();
    // Windows dispatches the validated URI to its registered protocol handler.
    unsafe { ShellExecuteW(null_mut(), null(), link.as_ptr(), null(), null(), 1) > 32 }
}

#[cfg(not(windows))]
pub(super) fn open_link(link: &str) -> bool {
    let handler = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    thread::Builder::new()
        .spawn({
            let link = link.to_owned();
            move || {
                let _ = Command::new(handler).arg(link).status();
            }
        })
        .is_ok()
}

fn discover() -> Option<PathBuf> {
    let name = if cfg!(windows) { "codex.exe" } else { "codex" };
    let mut candidates: Vec<_> = std::env::var_os("PATH")
        .iter()
        .flat_map(std::env::split_paths)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(name))
        .filter(|path| path.is_file())
        .collect();
    #[cfg(windows)]
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let bin = PathBuf::from(local).join("OpenAI/Codex/bin");
        candidates.push(bin.join(name));
        if let Ok(installs) = bin.read_dir() {
            let mut installs: Vec<_> = installs
                .flatten()
                .filter_map(|entry| {
                    let file = entry.path().join(name);
                    Some((file.metadata().ok()?.modified().ok()?, file))
                })
                .collect();
            installs.sort_unstable_by(|a, b| b.cmp(a));
            candidates.extend(installs.into_iter().map(|(_, path)| path));
        }
    }
    candidates.into_iter().find(|path| {
        let child = command(path)
            .args(["queue", "--help"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn();
        child
            .ok()
            .and_then(|mut child| {
                let stdout = collect(child.stdout.take()?);
                wait(&mut child, RPC_TIMEOUT)
                    .filter(|status| status.success())
                    .and_then(|_| stdout.recv_timeout(RPC_TIMEOUT).ok())
            })
            .is_some_and(|help| {
                ["--thread", "--message", "--resume"]
                    .iter()
                    .all(|arg| help.contains(arg))
            })
    })
}

fn queue(exe: &Path, id: &str, prompt: &str) -> Delivery {
    // Pass the prompt as a single argument to the executable, without a shell.
    let Ok(mut child) = command(exe)
        .args(["queue", "--thread", id, "--resume", "--message", prompt])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
    else {
        return Delivery::Failed;
    };
    let stderr = collect(child.stderr.take().expect("piped stderr"));
    let Some(status) = wait(&mut child, QUEUE_TIMEOUT) else {
        return Delivery::Unconfirmed;
    };
    let warning = stderr
        .recv_timeout(RPC_TIMEOUT)
        .unwrap_or_default()
        .to_ascii_lowercase();
    queue_result(
        status.success(),
        warning.contains("resume") || warning.contains("daemon"),
    )
}

pub(super) fn queue_result(success: bool, resume_warning: bool) -> Delivery {
    match (success, resume_warning) {
        (true, false) => Delivery::Queued,
        (true, true) => Delivery::NeedsOpen,
        (false, _) => Delivery::Unconfirmed,
    }
}

fn collect(pipe: impl Read + Send + 'static) -> mpsc::Receiver<String> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = pipe.take(32 * 1024).read_to_end(&mut bytes);
        let _ = tx.send(String::from_utf8_lossy(&bytes).into_owned());
    });
    rx
}

fn wait(child: &mut Child, timeout: Duration) -> Option<std::process::ExitStatus> {
    let deadline = Instant::now() + timeout;
    while let Ok(status) = child.try_wait() {
        if status.is_some() {
            return status;
        }
        if Instant::now() >= deadline {
            break;
        }
        thread::sleep(Duration::from_millis(25));
    }
    let _ = child.kill();
    let _ = child.wait();
    None
}

#[derive(Debug)]
enum RpcError {
    Unavailable,
    Rejected,
    Unsupported,
}

struct Server {
    child: Child,
    input: ChildStdin,
    lines: mpsc::Receiver<Vec<u8>>,
    sequence: u64,
}

impl Server {
    fn open(exe: &Path) -> Result<Self, RpcError> {
        let mut child = command(exe)
            .args(["app-server", "--listen", "stdio://"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| RpcError::Unavailable)?;
        let input = child.stdin.take().expect("piped stdin");
        let mut stdout = BufReader::new(child.stdout.take().expect("piped stdout"));
        let (tx, lines) = mpsc::sync_channel(2);
        thread::spawn(move || {
            loop {
                let mut line = Vec::new();
                match (&mut stdout)
                    .take(MAX_RPC_LINE + 1)
                    .read_until(b'\n', &mut line)
                {
                    Ok(bytes) if bytes > 0 && bytes as u64 <= MAX_RPC_LINE => {
                        if tx.send(line).is_err() {
                            break;
                        }
                    }
                    _ => break,
                }
            }
        });
        let mut server = Self {
            child,
            input,
            lines,
            sequence: 0,
        };
        server.call("initialize", json!({
            "clientInfo": {"name":"seamstress_chat","title":"Seamstress Ask Codex","version":env!("CARGO_PKG_VERSION")}
        }))?;
        server.write(&json!({"method":"initialized"}))?;
        Ok(server)
    }

    fn write(&mut self, value: &Value) -> Result<(), RpcError> {
        writeln!(self.input, "{value}").map_err(|_| RpcError::Unavailable)
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, RpcError> {
        self.sequence += 1;
        let id = self.sequence;
        self.write(&json!({"id":id,"method":method,"params":params}))?;
        let deadline = Instant::now() + RPC_TIMEOUT;
        loop {
            let remaining = deadline
                .checked_duration_since(Instant::now())
                .ok_or(RpcError::Unavailable)?;
            let line = self
                .lines
                .recv_timeout(remaining)
                .map_err(|_| RpcError::Unavailable)?;
            let mut response: Value =
                serde_json::from_slice(&line).map_err(|_| RpcError::Unavailable)?;
            if response["id"].as_u64() != Some(id) || response.get("method").is_some() {
                continue;
            }
            if let Some(error) = response.get("error") {
                let unsupported = error["code"].as_i64() == Some(-32601)
                    || error["message"].as_str().is_some_and(|message| {
                        let message = message.to_ascii_lowercase();
                        message.contains("unsupported") || message.contains("does not support")
                    });
                return Err(if unsupported {
                    RpcError::Unsupported
                } else {
                    RpcError::Rejected
                });
            }
            return response
                .as_object_mut()
                .and_then(|response| response.remove("result"))
                .ok_or(RpcError::Unavailable);
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn read_history(
    exe: &Path,
    server: &mut Option<Server>,
    id: &str,
) -> Result<Snapshot, &'static str> {
    const UNAVAILABLE: &str = "Saved replies are unavailable. Try again or open the chat in Codex.";
    if server.is_none() {
        *server = Some(Server::open(exe).map_err(|_| UNAVAILABLE)?);
    }
    let server = server.as_mut().unwrap();
    let info = server
        .call("thread/read", json!({"threadId":id,"includeTurns":false}))
        .map_err(|error| match error {
            RpcError::Rejected => {
                "Codex could not find this local chat. Open it in Codex and copy its link again."
            }
            _ => UNAVAILABLE,
        })?;
    let thread = &info["thread"];
    if thread["id"].as_str() != Some(id) {
        return Err(UNAVAILABLE);
    }
    let title = thread["name"]
        .as_str()
        .filter(|name| !name.trim().is_empty())
        .map(|name| name.chars().take(96).collect());
    let messages = match pages(server, id, thread["historyMode"] == "legacy") {
        Err(RpcError::Unsupported) if thread["historyMode"] != "legacy" => pages(server, id, true),
        result => result,
    }
    .map_err(|_| UNAVAILABLE)?;
    Ok(Snapshot { title, messages })
}

fn pages(server: &mut Server, id: &str, turns: bool) -> Result<Vec<Message>, RpcError> {
    let mut history = History::default();
    let mut cursor: Option<String> = None;
    for _ in 0..4 {
        let (method, mut params) = if turns {
            (
                "thread/turns/list",
                json!({"threadId":id,"sortDirection":"desc","itemsView":"full","limit":4}),
            )
        } else {
            (
                "thread/items/list",
                json!({"threadId":id,"sortDirection":"desc","limit":32}),
            )
        };
        if let Some(cursor) = &cursor {
            params["cursor"] = Value::String(cursor.clone());
        }
        let page = server.call(method, params)?;
        for row in page["data"].as_array().ok_or(RpcError::Unavailable)? {
            if turns {
                let turn_id = row["id"].as_str().ok_or(RpcError::Unavailable)?;
                for item in row["items"]
                    .as_array()
                    .ok_or(RpcError::Unavailable)?
                    .iter()
                    .rev()
                {
                    history.push_item(turn_id, item);
                }
            } else {
                history.push(row);
            }
        }
        let next = page["nextCursor"].as_str().map(str::to_owned);
        if history.messages.len() >= MAX_MESSAGES || next.is_none() || next == cursor {
            break;
        }
        cursor = next;
    }
    Ok(history.finish())
}

#[derive(Default)]
pub(super) struct History {
    seen: HashSet<(String, String)>,
    messages: Vec<Message>,
}

impl History {
    pub(super) fn push(&mut self, row: &Value) {
        if let Some(turn_id) = row["turnId"].as_str() {
            self.push_item(turn_id, &row["item"]);
        }
    }

    fn push_item(&mut self, turn_id: &str, item: &Value) {
        if self.messages.len() >= MAX_MESSAGES {
            return;
        }
        let Some(id) = item["id"].as_str() else {
            return;
        };
        let (assistant, text) = match item["type"].as_str() {
            Some("agentMessage") if item["moderation"]["moderated"] != true => {
                let Some(text) = item["text"].as_str() else {
                    return;
                };
                (true, text.chars().take(12_000).collect::<String>())
            }
            Some("userMessage") => {
                let Some(content) = item["content"].as_array() else {
                    return;
                };
                let text = content
                    .iter()
                    .filter(|part| part["type"] == "text")
                    .filter_map(|part| part["text"].as_str())
                    .flat_map(|part| part.chars().chain(std::iter::once('\n')))
                    .take(12_000)
                    .collect();
                (false, text)
            }
            _ => return,
        };
        let key = (turn_id.to_owned(), id.to_owned());
        if !text.trim().is_empty() && self.seen.insert(key.clone()) {
            self.messages.push(Message {
                key,
                assistant,
                text: text.trim_end().into(),
            });
        }
    }

    pub(super) fn finish(mut self) -> Vec<Message> {
        self.messages.reverse();
        self.messages
    }
}
