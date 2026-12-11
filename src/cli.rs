//! Process entry points for attaching to an editor and hosting unattended sessions.
use crate::{
    bridge,
    document::Document,
    gpu::GpuContext,
    session::{EditorSession, schema},
};
use serde_json::{Value, json};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

// Leave room for the authenticated bridge envelope within its 4 MB bound.
const STREAM_LINE_LIMIT: usize = 3_900_000;
const MAX_WAIT_MS: u64 = 86_400_000;

pub fn run(args: &[String]) -> Option<Result<(), String>> {
    let help = |arg: &str| matches!(arg, "--help" | "-h" | "help");
    if (args.len() == 1 && help(&args[0]))
        || (args.len() == 2 && matches!(args[0].as_str(), "agent" | "serve") && help(&args[1]))
    {
        println!("{HELP}");
        return Some(Ok(()));
    }
    match args.first().map(String::as_str) {
        Some("agent") => Some(client(args)),
        Some("serve") => Some(serve(args)),
        _ => native_arguments(args).err().map(Err),
    }
}

const HELP: &str = "Seamstress
Usage:
  texture-workshop [IMAGE] [--image PATH] [--workspace DIR] [--session FILE]
  texture-workshop agent [--session FILE] find QUERY
  texture-workshop agent [--session FILE] explain METHOD [--field PATH] [--example NAME]
  texture-workshop agent schema [METHOD]
  texture-workshop agent --session FILE call METHOD [--params-file FILE]
  texture-workshop agent --session FILE stream
  texture-workshop agent --session FILE wait --job ID --timeout-ms MS
  texture-workshop serve --headless [--workspace DIR] [--session FILE] [--project FILE] [--read-only]

Native capture: --screenshot FILE, --close-after-capture.
Help: --help, -h, help (exits without opening a window or accessing a session).
Find: texture-workshop agent find \"change layer opacity\"
Explain: texture-workshop agent explain asset.layer.update --field opacity
Read project.get for the current IDs and revision, put the adapted example in a
JSON file, then call the method with --session and --params-file. Add --session
to discovery for the running editor's contracts. Schema prints full local contracts.
Agent stream reads correlated JSONL requests from stdin; diagnostics use stderr.
Authored commands require the revision/session guards described by their schema.
Open .twproj files through project.open, or serve --headless --project FILE.";

fn native_arguments(args: &[String]) -> Result<(), String> {
    let mut index = 0;
    while let Some(arg) = args.get(index) {
        match arg.as_str() {
            "--workspace" | "--session" | "--image" | "--screenshot" => {
                args.get(index + 1)
                    .filter(|value| !value.starts_with("--"))
                    .ok_or_else(|| format!("Missing value for {arg}; use --help"))?;
                index += 2;
            }
            "--close-after-capture" => index += 1,
            _ if index == 0 && !arg.starts_with('-') => index += 1,
            _ => {
                return Err(format!(
                    "Unknown native argument {arg}; use --help. Open .twproj files through project.open or serve --headless --project FILE."
                ));
            }
        }
    }
    Ok(())
}

#[derive(Debug, PartialEq)]
enum AgentCommand<'a> {
    Find(&'a str),
    Explain {
        method: &'a str,
        field: Option<&'a str>,
        example: Option<&'a str>,
    },
    Call {
        method: &'a str,
        params_file: Option<&'a str>,
    },
    Stream,
    Wait {
        job: u64,
        timeout_ms: u64,
    },
}

#[derive(Debug, PartialEq)]
struct AgentArguments<'a> {
    session: Option<&'a str>,
    command: AgentCommand<'a>,
}

#[derive(Debug, PartialEq)]
struct ServeArguments<'a> {
    workspace: Option<&'a str>,
    session: Option<&'a str>,
    project: Option<&'a str>,
    read_only: bool,
}

fn invocation_value<'a>(
    args: &'a [String],
    index: &mut usize,
    duplicate: bool,
) -> Result<&'a str, String> {
    let key = &args[*index];
    if duplicate {
        return Err(format!("Duplicate option {key}"));
    }
    let value = args
        .get(*index + 1)
        .filter(|value| !value.trim().is_empty() && !value.starts_with('-'))
        .ok_or_else(|| format!("Missing nonempty value for {key}"))?;
    *index += 2;
    Ok(value)
}

fn agent_arguments(args: &[String]) -> Result<AgentArguments<'_>, String> {
    (|| {
        let (mut session, mut params_file, mut job, mut timeout, mut field, mut example) =
            (None, None, None, None, None, None);
        let mut operands = Vec::new();
        let mut index = 1;
        while let Some(arg) = args.get(index) {
            match arg.as_str() {
                "--session" => session = Some(invocation_value(args, &mut index, session.is_some())?),
                "--params-file" => params_file = Some(invocation_value(args, &mut index, params_file.is_some())?),
                "--job" => job = Some(invocation_value(args, &mut index, job.is_some())?),
                "--timeout-ms" => timeout = Some(invocation_value(args, &mut index, timeout.is_some())?),
                "--field" => field = Some(invocation_value(args, &mut index, field.is_some())?),
                "--example" => example = Some(invocation_value(args, &mut index, example.is_some())?),
                flag if flag.starts_with('-') => return Err(format!("Unknown agent option {}", flag.split('=').next().unwrap_or(flag))),
                value => { operands.push(value); index += 1; }
            }
        }
        let command = match operands.as_slice() {
            ["find", query] if !query.trim().is_empty() => {
                if params_file.is_some() || job.is_some() || timeout.is_some() || field.is_some() || example.is_some() {
                    return Err("find accepts only --session".into());
                }
                return Ok(AgentArguments { session, command: AgentCommand::Find(query) });
            }
            ["explain", method] if !method.trim().is_empty() => {
                if params_file.is_some() || job.is_some() || timeout.is_some() {
                    return Err("explain accepts --session, --field and --example".into());
                }
                return Ok(AgentArguments { session, command: AgentCommand::Explain { method, field, example }});
            }
            ["call", method] if !method.trim().is_empty() => {
                if job.is_some() || timeout.is_some() { return Err("call accepts --params-file, not wait options".into()); }
                AgentCommand::Call { method, params_file }
            }
            ["stream"] => {
                if params_file.is_some() || job.is_some() || timeout.is_some() { return Err("stream accepts only --session".into()); }
                AgentCommand::Stream
            }
            ["wait"] => {
                if params_file.is_some() { return Err("wait does not accept --params-file".into()); }
                let job = job.ok_or("wait requires --job <id>")?
                    .parse::<u64>().ok().filter(|id| *id > 0)
                    .ok_or("Job ID must be a positive integer")?;
                let timeout_ms = timeout.ok_or("wait requires --timeout-ms <milliseconds>")?
                    .parse::<u64>().ok().filter(|ms| (1..=MAX_WAIT_MS).contains(ms))
                    .ok_or("Wait timeout must be between 1 and 86400000 milliseconds")?;
                AgentCommand::Wait { job, timeout_ms }
            }
            _ => return Err("Use exactly one find, explain, call, stream, or wait command; extra operands are not accepted".into()),
        };
        if field.is_some() || example.is_some() {
            return Err("--field and --example require explain".into());
        }
        Ok(AgentArguments { session: Some(session.ok_or("agent requires --session <file>")?), command })
    })().map_err(|error: String| format!("Invalid agent invocation: {error}"))
}

fn serve_arguments(args: &[String]) -> Result<ServeArguments<'_>, String> {
    (|| {
        let (mut workspace, mut session, mut project) = (None, None, None);
        let (mut headless, mut read_only) = (false, false);
        let mut index = 1;
        while let Some(arg) = args.get(index) {
            match arg.as_str() {
                "--workspace" => {
                    workspace = Some(invocation_value(args, &mut index, workspace.is_some())?)
                }
                "--session" => {
                    session = Some(invocation_value(args, &mut index, session.is_some())?)
                }
                "--project" => {
                    project = Some(invocation_value(args, &mut index, project.is_some())?)
                }
                "--headless" if !headless => {
                    headless = true;
                    index += 1;
                }
                "--read-only" if !read_only => {
                    read_only = true;
                    index += 1;
                }
                "--headless" | "--read-only" => return Err(format!("Duplicate option {arg}")),
                flag if flag.starts_with('-') => {
                    return Err(format!(
                        "Unknown serve option {}",
                        flag.split('=').next().unwrap_or(flag)
                    ));
                }
                _ => return Err("serve accepts options only, not positional operands".into()),
            }
        }
        if !headless {
            return Err("Use serve --headless to start an unattended editor".into());
        }
        Ok(ServeArguments {
            workspace,
            session,
            project,
            read_only,
        })
    })()
    .map_err(|error: String| format!("Invalid serve invocation: {error}"))
}

fn client(args: &[String]) -> Result<(), String> {
    if args.get(1).map(String::as_str) == Some("schema") {
        return offline_schema(&args[2..]);
    }
    let invocation = match agent_arguments(args) {
        Ok(invocation) => invocation,
        Err(error) => {
            println!(
                "{}",
                json!({"ok":false,"error_code":"invalid_request","error":error})
            );
            return Err(error);
        }
    };
    let discovery = match &invocation.command {
        AgentCommand::Find(query) => Some(("capabilities.find", json!({"query":query}))),
        AgentCommand::Explain {
            method,
            field,
            example,
        } => {
            let mut params = json!({"command":method});
            if let Some(field) = field {
                params["field"] = json!(field);
            }
            if let Some(example) = example {
                params["example"] = json!(example);
            }
            Some(("capabilities.explain", params))
        }
        _ => None,
    };
    if let Some((method, params)) = discovery {
        return discover(invocation.session.map(Path::new), method, params);
    }
    let session = Path::new(
        invocation
            .session
            .expect("execution commands require a session"),
    );
    let (method, params_file) = match invocation.command {
        AgentCommand::Stream => return stream(session),
        AgentCommand::Wait { job, timeout_ms } => return wait(session, job, timeout_ms),
        AgentCommand::Call {
            method,
            params_file,
        } => (method, params_file),
        AgentCommand::Find(_) | AgentCommand::Explain { .. } => unreachable!(),
    };
    let params = if let Some(path) = params_file {
        if std::fs::metadata(path).map_err(|e| e.to_string())?.len() > 3_900_000 {
            return Err(
                "Command parameters exceed transport limit; use an asset resource file".into(),
            );
        }
        serde_json::from_slice::<Value>(&std::fs::read(path).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?
    } else {
        json!({})
    };
    if !params.is_object() {
        return Err("Command parameters must be a JSON object".into());
    }
    match bridge::call(session, method, params) {
        Ok(result) => {
            println!("{}", json!({"ok":true,"result":result}));
            Ok(())
        }
        Err(error) => {
            println!(
                "{}",
                json!({"ok":false,"error":error,"error_code":error_code(&error)})
            );
            Err(error)
        }
    }
}

fn discover(session: Option<&Path>, method: &str, params: Value) -> Result<(), String> {
    use crate::session::schema::discovery::{Host, dispatch};
    let (result, source) = if let Some(session) = session {
        let result = bridge::call(session, method, params).map_err(|error| {
            if error.starts_with("Unknown command schema")
                || error.starts_with("Unknown editor method capabilities.")
                || error.starts_with("Unknown asset command capabilities.")
            {
                "Running editor does not support live discovery; omit --session for local discovery or update the editor".to_string()
            } else {
                error
            }
        });
        (result, "live_session")
    } else {
        (
            dispatch(method, &params, Host::Offline).expect("CLI discovery method"),
            "local_binary",
        )
    };
    let failure = result.as_ref().err().cloned();
    let mut response = envelope(result);
    if failure.is_some() && session.is_none() {
        response["error_code"] = json!("invalid_request");
    }
    response["source"] = json!(source);
    println!("{response}");
    failure.map_or(Ok(()), Err)
}

fn offline_schema(args: &[String]) -> Result<(), String> {
    let result = match args {
        [] => Ok(schema::inspection()),
        [method] if !method.starts_with('-') && !method.trim().is_empty() => schema::definitions()
            .iter()
            .find(|schema| schema.method == method)
            .map(|schema| schema.describe())
            .ok_or_else(|| format!("Unknown command schema: {method}")),
        _ => Err("Use agent schema [command]; options are not accepted".into()),
    };
    let failure = result.as_ref().err().cloned();
    let mut response = envelope(result);
    if failure.is_some() {
        // A user-supplied command name must not classify a local argument error
        // as a remote GPU, cancellation or other runtime failure.
        response["error_code"] = json!("invalid_request");
    }
    response["source"] = json!("local_binary");
    println!("{response}");
    failure.map_or(Ok(()), Err)
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct StreamCommand {
    id: Value,
    method: String,
    params: Value,
}

fn valid_id(id: &Value) -> bool {
    id.is_string() || id.as_i64().is_some() || id.as_u64().is_some()
}

fn envelope(result: Result<Value, String>) -> Value {
    match result {
        Ok(result) => json!({"ok":true,"result":result}),
        Err(error) => json!({"ok":false,"error_code":error_code(&error),"error":error}),
    }
}

// Drain an oversized line without allocating its remainder, so the next request
// still starts at the next line boundary. EOF also terminates a final JSON line.
fn read_line(reader: &mut impl BufRead) -> Result<Option<Result<Vec<u8>, String>>, String> {
    let mut bytes = Vec::new();
    let mut oversized = false;
    loop {
        let available = reader.fill_buf().map_err(|e| e.to_string())?;
        if available.is_empty() {
            return Ok(if oversized {
                Some(Err("Stream line exceeds transport limit".into()))
            } else if bytes.is_empty() {
                None
            } else {
                Some(Ok(bytes))
            });
        }
        let newline = available.iter().position(|&byte| byte == b'\n');
        let count = newline.unwrap_or(available.len());
        if !oversized {
            if bytes.len() + count > STREAM_LINE_LIMIT {
                oversized = true;
                bytes.clear();
            } else {
                bytes.extend_from_slice(&available[..count]);
            }
        }
        reader.consume(count + usize::from(newline.is_some()));
        if newline.is_some() {
            return Ok(Some(if oversized {
                Err("Stream line exceeds transport limit".into())
            } else {
                Ok(bytes)
            }));
        }
    }
}

fn stream(session: &Path) -> Result<(), String> {
    let stdin = std::io::stdin();
    let mut reader = stdin.lock();
    let stdout = std::io::stdout();
    let mut writer = stdout.lock();
    while let Some(line) = read_line(&mut reader)? {
        let mut id = Value::Null;
        let result = match line {
            Err(error) => Err(error),
            Ok(bytes) => {
                if bytes.iter().all(u8::is_ascii_whitespace) {
                    continue;
                }
                if let Ok(value) = serde_json::from_slice::<Value>(&bytes)
                    && let Some(value) = value.get("id").filter(|value| valid_id(value))
                {
                    id = value.clone();
                }
                match serde_json::from_slice::<StreamCommand>(&bytes) {
                    Ok(command)
                        if valid_id(&command.id)
                            && !command.method.trim().is_empty()
                            && command.params.is_object() =>
                    {
                        bridge::call(session, &command.method, command.params)
                    }
                    _ => Err("Invalid stream request: require only id (string or integer), method (nonempty string), and params (object)".into()),
                }
            }
        };
        let mut response = envelope(result);
        response["id"] = id;
        serde_json::to_writer(&mut writer, &response).map_err(|e| e.to_string())?;
        writer.write_all(b"\n").map_err(|e| e.to_string())?;
        writer.flush().map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn wait(session: &Path, job: u64, timeout_ms: u64) -> Result<(), String> {
    let result = wait_for_job(session, job, Duration::from_millis(timeout_ms));
    println!("{}", envelope(result.clone()));
    result.map(|_| ())
}

fn wait_for_job(session: &Path, job: u64, timeout: Duration) -> Result<Value, String> {
    let deadline = Instant::now() + timeout;
    let mut backoff = Duration::from_millis(25);
    loop {
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .filter(|duration| !duration.is_zero())
            .ok_or("Job wait deadline exceeded")?;
        let status =
            bridge::call_with_timeout(session, "job.status", json!({"id":job}), remaining)?;
        if Instant::now() >= deadline {
            return Err("Job wait deadline exceeded".into());
        }
        match status["state"].as_str() {
            Some("complete") => return Ok(status),
            Some("error") => {
                return Err(format!(
                    "Job failed: {}",
                    status["error"].as_str().unwrap_or("Unknown error")
                ));
            }
            Some("cancelled") => return Err("Job cancelled".into()),
            Some("accepted" | "running") => {}
            _ => return Err("Invalid job status response".into()),
        }
        std::thread::sleep(backoff.min(deadline.saturating_duration_since(Instant::now())));
        backoff = (backoff * 2).min(Duration::from_millis(250));
    }
}

fn serve(args: &[String]) -> Result<(), String> {
    let invocation = serve_arguments(args)?;
    let root = invocation
        .workspace
        .map(PathBuf::from)
        .unwrap_or(std::env::current_dir().map_err(|e| e.to_string())?)
        .canonicalize()
        .map_err(|e| e.to_string())?;
    let path = root.join(
        invocation
            .session
            .unwrap_or("texture-workshop-session.json"),
    );
    let parent = path
        .parent()
        .ok_or("Session path needs a directory")?
        .canonicalize()
        .map_err(|e| e.to_string())?;
    if !parent.starts_with(&root) {
        return Err("Session file must be inside the workspace".into());
    }
    let gpu = GpuContext::headless()?;
    let mut editor = EditorSession::new(Document::default());
    editor.attach_gpu(gpu);
    configure_serve_project(&mut editor, &root, &invocation)?;
    let bridge = bridge::Bridge::start(&root, &path)?;
    eprintln!("Seamstress unattended session {}", path.display());
    loop {
        editor.poll_assets();
        editor.poll_observations();
        editor.poll_presets();
        editor.poll_stabilized_paint();
        match bridge
            .requests
            .recv_timeout(std::time::Duration::from_millis(20))
        {
            Ok(mut request) => {
                if !request.is_current() {
                    continue;
                }
                if request.method == "session.close" {
                    let result = request.params["expected_revision"]
                        .as_u64()
                        .ok_or("Missing expected_revision".to_string())
                        .and_then(|revision| editor.check_revision(revision))
                        .map(|_| json!({"closed":true}));
                    let close = result.is_ok();
                    let _ = request.reply.send(result);
                    if close {
                        break;
                    }
                } else if editor.requires_stabilized_request(&request) {
                    editor.defer_stabilized_paint(request, root.clone());
                } else if EditorSession::is_preset_io(&request.method) {
                    editor.defer_preset(request, root.clone(), false);
                } else if EditorSession::is_observation(&request.method) {
                    editor.defer_observation(request);
                } else {
                    let result =
                        editor.command_shared(&request.method, request.params.take(), &root);
                    let _ = request.reply.send_shared(result);
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    Ok(())
}

fn configure_serve_project(
    editor: &mut EditorSession,
    root: &Path,
    invocation: &ServeArguments<'_>,
) -> Result<(), String> {
    if let Some(project) = invocation.project {
        let project = bridge::resolve_path(root, project, true)?;
        editor.open_project(0, &project, invocation.read_only)?;
    } else {
        editor.read_only = invocation.read_only;
    }
    Ok(())
}

pub fn error_code(message: &str) -> &'static str {
    if message.contains("deadline exceeded") {
        "timeout"
    } else if message.starts_with("Project revision conflict") {
        "revision_conflict"
    } else if message.starts_with("Session identity changed") {
        "session_changed"
    } else if message.starts_with("request_id was already") {
        "request_id_conflict"
    } else if message.contains("read-only") {
        "read_only"
    } else if message.contains("stale") {
        "stale_binding"
    } else if message.contains("cancelled") {
        "cancelled"
    } else if message.contains("GPU") || message.contains("gpu") {
        "gpu_error"
    } else if message.contains("limit") || message.contains("budget") {
        "resource_limit"
    } else {
        "invalid_request"
    }
}

#[cfg(test)]
mod entrypoint_tests {
    use super::*;
    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).into()).collect()
    }
    #[test]
    fn strict_documented_agent_forms_preserve_option_order_and_numeric_limits() {
        assert_eq!(
            agent_arguments(&args(&[
                "agent",
                "call",
                "project.get",
                "--params-file",
                "parameters.json",
                "--session",
                "session.json"
            ])),
            Ok(AgentArguments {
                session: Some("session.json"),
                command: AgentCommand::Call {
                    method: "project.get",
                    params_file: Some("parameters.json")
                }
            })
        );
        assert_eq!(
            agent_arguments(&args(&["agent", "stream", "--session", "session.json"])),
            Ok(AgentArguments {
                session: Some("session.json"),
                command: AgentCommand::Stream
            })
        );
        for (job, timeout) in [(1, 1), (u64::MAX, MAX_WAIT_MS)] {
            assert_eq!(
                agent_arguments(&args(&[
                    "agent",
                    "--timeout-ms",
                    &timeout.to_string(),
                    "--job",
                    &job.to_string(),
                    "--session",
                    "session.json",
                    "wait"
                ])),
                Ok(AgentArguments {
                    session: Some("session.json"),
                    command: AgentCommand::Wait {
                        job,
                        timeout_ms: timeout
                    }
                })
            );
        }
    }

    #[test]
    fn strict_option_values_commands_and_subcommand_options_are_unambiguous() {
        for values in [
            vec!["agent"],
            vec!["agent", "--session"],
            vec!["agent", "--session", ""],
            vec!["agent", "--session", " ", "call", "project.get"],
            vec!["agent", "--session", "s", "call"],
            vec!["agent", "--session", "s", "call", ""],
            vec!["agent", "--session", "s", "call", "project.get", "stream"],
            vec![
                "agent",
                "--session",
                "s",
                "--params-file",
                "call",
                "project.get",
            ],
            vec![
                "agent",
                "--session",
                "s",
                "call",
                "project.get",
                "--params-file",
            ],
            vec!["agent", "--session", "s", "stream", "--job", "1"],
            vec![
                "agent",
                "--session",
                "s",
                "wait",
                "--params-file",
                "p",
                "--job",
                "1",
                "--timeout-ms",
                "1",
            ],
            vec![
                "agent",
                "--session",
                "s",
                "wait",
                "--job",
                "1",
                "--job",
                "2",
                "--timeout-ms",
                "1",
            ],
            vec![
                "agent",
                "--session",
                "s",
                "wait",
                "--job",
                "1",
                "--timeout-ms",
                "1",
                "--timeout-ms",
                "2",
            ],
            vec![
                "agent",
                "--session",
                "s",
                "wait",
                "--job",
                "18446744073709551616",
                "--timeout-ms",
                "1",
            ],
            vec![
                "agent",
                "--session",
                "s",
                "wait",
                "--job",
                "1.5",
                "--timeout-ms",
                "1",
            ],
            vec![
                "agent",
                "--session",
                "s",
                "wait",
                "--job",
                "1",
                "--timeout-ms",
                "0",
            ],
            vec![
                "agent",
                "--session",
                "s",
                "wait",
                "--job",
                "1",
                "--timeout-ms",
                "18446744073709551616",
            ],
        ] {
            assert!(
                agent_arguments(&args(&values)).is_err(),
                "Accepted malformed arguments: {values:?}"
            );
        }
        for values in [
            vec!["serve"],
            vec!["serve", "--headless", "--session"],
            vec!["serve", "--headless", "--session", ""],
            vec!["serve", "--headless", "--project", "--read-only"],
            vec!["serve", "--headless", "--session", "a", "--session", "b"],
            vec!["serve", "--headless", "--read-only", "false"],
        ] {
            assert!(
                serve_arguments(&args(&values)).is_err(),
                "Accepted malformed arguments: {values:?}"
            );
        }
    }

    #[test]
    fn strict_read_only_flag_protects_an_empty_unattended_session() {
        let values = args(&[
            "serve",
            "--read-only",
            "--session",
            "reader.json",
            "--headless",
        ]);
        let invocation = serve_arguments(&values).unwrap();
        assert_eq!(
            invocation,
            ServeArguments {
                workspace: None,
                session: Some("reader.json"),
                project: None,
                read_only: true
            }
        );
        let mut editor = EditorSession::new(Document::default());
        let document = editor.document.clone();
        let root = Path::new("never-created-cli-workspace");
        configure_serve_project(&mut editor, root, &invocation).unwrap();
        let error=editor.command("asset.layer.add",json!({"expected_revision":0,"session_id":editor.session_id,"request_id":"readonly-invocation","texture_set_id":1,"name":"Rejected","operation":{"type":"fill"}}),root).unwrap_err();
        assert!(
            error.contains("read-only"),
            "Mutation was not rejected by the read-only guard: {error}"
        );
        assert_eq!(editor.document, document);
        assert_eq!(editor.revision, 0);
        assert_eq!(editor.history.counts(), (0, 0));
        assert_eq!(
            editor.command("project.get", json!({}), root).unwrap()["read_only"],
            true
        );
    }

    #[test]
    fn strict_invalid_agent_arguments_reject_before_session_or_parameter_reads() {
        for values in [
            vec![
                "agent",
                "--session",
                "never-created-session.json",
                "call",
                "project.get",
                "--misspelled",
            ],
            vec![
                "agent",
                "--session",
                "never-created-session.json",
                "call",
                "project.get",
                "extra",
            ],
            vec![
                "agent",
                "--session",
                "never-created-session.json",
                "--session",
                "other.json",
                "call",
                "project.get",
            ],
            vec![
                "agent",
                "--session",
                "never-created-session.json",
                "call",
                "project.get",
                "--params-file",
                "never-created-params.json",
                "--params-file",
                "other.json",
            ],
            vec![
                "agent",
                "--session",
                "never-created-session.json",
                "call",
                "project.get",
                "--job",
                "1",
            ],
            vec![
                "agent",
                "--session",
                "never-created-session.json",
                "stream",
                "--params-file",
                "never-created-params.json",
            ],
            vec![
                "agent",
                "--session",
                "never-created-session.json",
                "wait",
                "--job",
                "0",
                "--timeout-ms",
                "100",
            ],
            vec![
                "agent",
                "--session",
                "never-created-session.json",
                "wait",
                "--job",
                "1",
                "--timeout-ms",
                "86400001",
            ],
        ] {
            let error = run(&args(&values)).unwrap().unwrap_err();
            assert!(
                error.starts_with("Invalid agent invocation:"),
                "Invocation reached a runtime read: {values:?}: {error}"
            );
        }
    }

    #[test]
    fn strict_invalid_serve_arguments_reject_before_workspace_or_gpu_access() {
        for suffix in [
            vec!["--misspelled"],
            vec!["extra"],
            vec!["--headless"],
            vec!["--workspace", "other"],
            vec!["--project"],
            vec!["--project", "a.twproj", "--project", "b.twproj"],
            vec!["--read-only", "--read-only"],
            vec!["--job", "1"],
        ] {
            let mut values = vec![
                "serve",
                "--headless",
                "--workspace",
                "never-created-cli-workspace",
            ];
            values.extend(suffix);
            let error = run(&args(&values)).unwrap().unwrap_err();
            assert!(
                error.starts_with("Invalid serve invocation:"),
                "Invocation reached workspace/GPU access: {values:?}: {error}"
            );
        }
    }
    #[test]
    fn help_exits_without_native_fallthrough_or_session_access() {
        for values in [
            vec!["--help"],
            vec!["-h"],
            vec!["help"],
            vec!["agent", "--help"],
            vec!["serve", "--help"],
        ] {
            assert!(
                matches!(run(&args(&values)), Some(Ok(()))),
                "Help fell through or accessed a missing session: {values:?}"
            );
        }
    }
    #[test]
    fn invalid_native_flags_fail_before_launch_while_supported_launches_fall_through() {
        assert!(
            matches!(run(&args(&["agent", "schema", "--help"])), Some(Err(_))),
            "Offline schemas must keep their strict JSON argument errors"
        );
        for values in [
            vec!["--project", "example.twproj"],
            vec!["--workspace"],
            vec!["--mcp", "--misspelled"],
            vec!["image.png", "--unknown"],
        ] {
            assert!(
                matches!(run(&args(&values)), Some(Err(_))),
                "Invalid flags fell through: {values:?}"
            );
        }
        for values in [
            vec![],
            vec!["image.png"],
            vec![
                "--workspace",
                "work",
                "--session",
                "session.json",
                "--image",
                "image.png",
            ],
            vec!["--screenshot", "capture.png", "--close-after-capture"],
        ] {
            assert!(
                run(&args(&values)).is_none(),
                "Supported native invocation was rejected: {values:?}"
            );
        }
    }
}
