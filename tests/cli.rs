use serde_json::{Value, json};
use std::{
    path::PathBuf,
    process::{Child, Command, Output, Stdio},
    time::{Duration, Instant},
};
use texture_workshop::{bridge, document::Document, session::EditorSession};

struct CliWorkspace(PathBuf);
impl CliWorkspace {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "tw-cli-validation-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&path).unwrap();
        Self(path.canonicalize().unwrap())
    }
    fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_texture-workshop"));
        command
            .current_dir(&self.0)
            .env("APPDATA", self.0.join("profile/roaming"))
            .env("LOCALAPPDATA", self.0.join("profile/local"))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }
}
impl Drop for CliWorkspace {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}

struct CliChild(Option<Child>);
impl CliChild {
    fn spawn(mut command: Command) -> Self {
        Self(Some(command.spawn().unwrap()))
    }
    fn output(mut self, timeout: Duration) -> Output {
        let started = Instant::now();
        loop {
            match self.0.as_mut().unwrap().try_wait().unwrap() {
                Some(_) => return self.0.take().unwrap().wait_with_output().unwrap(),
                None if started.elapsed() < timeout => {
                    std::thread::sleep(Duration::from_millis(10))
                }
                None => panic!("Owned CLI process exceeded its exit deadline"),
            }
        }
    }
}
impl Drop for CliChild {
    fn drop(&mut self) {
        if let Some(child) = &mut self.0 {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[test]
fn malformed_agent_invocations_send_no_request_to_an_existing_bridge() {
    let workspace = CliWorkspace::new();
    let session = workspace.0.join("session.json");
    let bridge = bridge::Bridge::start(&workspace.0, &session).unwrap();
    std::fs::write(workspace.0.join("malformed-params.json"), b"not valid JSON").unwrap();
    let session_before = std::fs::read(&session).unwrap();
    for suffix in [
        vec![
            "call",
            "asset.layer.add",
            "--params-file",
            "malformed-params.json",
            "--misspelled",
        ],
        vec!["call", "asset.layer.add", "extra"],
        vec!["call", "asset.layer.add", "--job", "1"],
        vec!["call", "asset.layer.add", "--session", "missing.json"],
        vec!["stream", "--params-file", "malformed-params.json"],
        vec!["wait", "--job", "1", "--timeout-ms", "0"],
        vec!["wait", "--job", "1", "--timeout-ms", "1", "--job", "2"],
    ] {
        let mut command = workspace.command();
        command
            .args(["agent", "--session"])
            .arg(&session)
            .args(&suffix);
        let output = CliChild::spawn(command).output(Duration::from_secs(10));
        assert!(!String::from_utf8_lossy(&output.stdout).contains(&bridge.session.token));
        assert!(!String::from_utf8_lossy(&output.stderr).contains(&bridge.session.token));
        assert!(
            !output.status.success(),
            "Malformed agent invocation succeeded"
        );
        let response: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(response["error_code"], "invalid_request");
        assert!(
            response["error"]
                .as_str()
                .unwrap()
                .starts_with("Invalid agent invocation:")
        );
        assert!(
            matches!(
                bridge.requests.try_recv(),
                Err(std::sync::mpsc::TryRecvError::Empty)
            ),
            "Malformed invocation reached the owning session"
        );
        assert!(!workspace.0.join("profile").exists());
        assert_eq!(std::fs::read_dir(&workspace.0).unwrap().count(), 2);
        assert!(
            std::fs::read(&session).unwrap() == session_before,
            "Malformed invocation changed the live session file"
        );
    }
}

#[test]
fn unattended_read_only_flag_rejects_mutation_without_an_initial_project() {
    let workspace = CliWorkspace::new();
    let session = workspace.0.join("readonly.json");
    let mut command = workspace.command();
    command
        .args(["serve", "--headless", "--read-only", "--workspace"])
        .arg(&workspace.0)
        .args(["--session", "readonly.json"]);
    let mut host = CliChild::spawn(command);
    let deadline = Instant::now() + Duration::from_secs(30);
    while !session.is_file() {
        if host.0.as_mut().unwrap().try_wait().unwrap().is_some() {
            let output = host.output(Duration::from_secs(1));
            panic!(
                "Read-only host exited before publishing its session: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
        assert!(
            Instant::now() < deadline,
            "Read-only host startup deadline exceeded"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    let before =
        bridge::call_with_timeout(&session, "project.get", json!({}), Duration::from_secs(5))
            .unwrap();
    assert_eq!(before["read_only"], true);
    let error=bridge::call_with_timeout(&session,"asset.layer.add",json!({"expected_revision":before["revision"],"session_id":before["session_id"],"request_id":"readonly-process","texture_set_id":1,"name":"Rejected","operation":{"type":"fill"}}),Duration::from_secs(5)).unwrap_err();
    assert!(
        error.contains("read-only"),
        "Host did not enforce read-only ownership"
    );
    let after =
        bridge::call_with_timeout(&session, "project.get", json!({}), Duration::from_secs(5))
            .unwrap();
    assert!(
        before == after,
        "Read-only mutation changed the project summary"
    );
    bridge::call_with_timeout(
        &session,
        "session.close",
        json!({"expected_revision":after["revision"]}),
        Duration::from_secs(5),
    )
    .unwrap();
    let output = host.output(Duration::from_secs(10));
    assert!(
        output.status.success(),
        "Owned read-only host failed to close"
    );
}

#[test]
fn commandline_client_edits_the_owning_session() {
    let root = std::env::temp_dir().join(format!(
        "tw-cli-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&root).unwrap();
    let path = root.join("session.json");
    let bridge = bridge::Bridge::start(&root, &path).unwrap();
    let caller = std::thread::spawn(move || {
        std::process::Command::new(env!("CARGO_BIN_EXE_texture-workshop"))
            .args(["agent", "--session"])
            .arg(path)
            .args(["call", "project.get"])
            .output()
            .unwrap()
    });
    let mut request = bridge
        .requests
        .recv_timeout(std::time::Duration::from_secs(10))
        .unwrap();
    let mut editor = EditorSession::new(Document::default());
    request
        .reply
        .send(editor.command(&request.method, request.params.take(), &root))
        .unwrap();
    drop(request);
    let output = caller.join().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let response: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(response["ok"], json!(true));
    assert_eq!(response["result"]["revision"], json!(0));
    assert!(!String::from_utf8_lossy(&output.stdout).contains("token"));
    drop(bridge);
    std::fs::remove_dir_all(root).unwrap();
}
