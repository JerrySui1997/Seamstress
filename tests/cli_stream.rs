use serde_json::{Value, json};
use std::{
    io::Write,
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use texture_workshop::{bridge, document::Document, session::EditorSession};

struct Owner {
    root: std::path::PathBuf,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<Vec<String>>>,
    secret: String,
}
impl Owner {
    fn new(
        mut reply: impl FnMut(
            &bridge::Request,
            &mut EditorSession,
            &std::path::Path,
        ) -> Result<Value, String>
        + Send
        + 'static,
    ) -> Self {
        let root = std::env::temp_dir().join(format!(
            "tw-cli-stream-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let bridge = bridge::Bridge::start(&root, &root.join("session.json")).unwrap();
        let secret = bridge.session.token.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let workspace = root.clone();
        let thread = std::thread::spawn(move || {
            let mut editor = EditorSession::new(Document::default());
            let mut methods = vec![];
            while !flag.load(Ordering::Relaxed) {
                if let Ok(request) = bridge.requests.recv_timeout(Duration::from_millis(10)) {
                    methods.push(request.method.clone());
                    let result = reply(&request, &mut editor, &workspace);
                    let _ = request.reply.send(result);
                }
            }
            methods
        });
        Self {
            root,
            stop,
            thread: Some(thread),
            secret,
        }
    }
    fn run(&self, args: &[&str], input: String) -> std::process::Output {
        let mut child = Command::new(env!("CARGO_BIN_EXE_texture-workshop"))
            .args(["agent", "--session"])
            .arg(self.root.join("session.json"))
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdin = child.stdin.take().unwrap();
        let writer = std::thread::spawn(move || {
            let _ = stdin.write_all(input.as_bytes());
        });
        let output = child.wait_with_output().unwrap();
        writer.join().unwrap();
        assert!(!String::from_utf8_lossy(&output.stdout).contains(&self.secret));
        assert!(!String::from_utf8_lossy(&output.stderr).contains(&self.secret));
        output
    }
}
impl Drop for Owner {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.thread.take().unwrap().join().unwrap();
        std::fs::remove_dir_all(&self.root).unwrap();
    }
}
fn lines(output: &std::process::Output) -> Vec<Value> {
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

#[test]
fn live_discovery_uses_the_session_routes_and_preserves_revision() {
    let owner = Owner::new(|r, editor, root| editor.command(&r.method, r.params.clone(), root));
    let output = owner.run(&["explain", "project.get"], String::new());
    assert!(output.status.success(), "{:?}", output.stderr);
    let response = &lines(&output)[0];
    assert_eq!(response["source"], "live_session");
    assert_eq!(response["result"]["routes"].as_array().unwrap().len(), 1);
    assert_eq!(response["result"]["routes"][0]["route"], "shared");

    let output = owner.run(
        &["explain", "project.load", "--field", "path"],
        String::new(),
    );
    assert!(output.status.success(), "{:?}", output.stderr);
    let response = &lines(&output)[0];
    assert_eq!(
        response["result"]["routes"][0]["schema_method"],
        "project.open"
    );
    assert_eq!(
        response["result"]["routes"][0]["example"]["params"]["path"],
        "material.twproj"
    );

    let output = owner.run(&["explain", "reconstruction.analyze"], String::new());
    assert!(!output.status.success());
    assert!(
        lines(&output)[0]["error"]
            .as_str()
            .unwrap()
            .contains("unavailable")
    );
    let output = owner.run(&["call", "project.get"], String::new());
    assert!(output.status.success());
    assert_eq!(lines(&output)[0]["result"]["revision"], 0);
}

#[test]
fn live_discovery_reports_an_older_editor_without_claiming_local_results() {
    let owner =
        Owner::new(|request, _, _| Err(format!("Unknown asset command {}", request.method)));
    let output = owner.run(&["find", "brush pressure"], String::new());
    assert!(!output.status.success());
    let rows = lines(&output);
    assert_eq!(rows[0]["source"], "live_session");
    assert!(
        rows[0]["error"]
            .as_str()
            .unwrap()
            .contains("omit --session")
    );
}

#[test]
fn one_shot_cli_forwards_native_input_and_explicit_asset_targets() {
    let cases = [
        (
            "input.send",
            json!({"expected_revision":0,"events":[
                {"type":"contact","device_id":4,"id":12,"phase":"start","x":20,"y":30,"force":0},
                {"type":"contact","device_id":4,"id":12,"phase":"move","x":30,"y":30,"force":0.7},
                {"type":"contact","device_id":4,"id":12,"phase":"end","x":30,"y":30,"force":null},
                {"type":"text","text":"笔刷"}
            ]}),
        ),
        (
            "asset.layer.add",
            json!({"expected_revision":7,"texture_set_id":3,"name":"Paint","operation":{"type":"paint"}}),
        ),
        (
            "paint.stroke",
            json!({"expected_revision":8,"texture_set_id":3,"layer_id":21,"mask":true,
            "stroke":{"evaluator_version":2,"reference_resolution":[64,32],"mode":"paint",
                "brush":{"radius":8},"path":{"space":"surface_brush","mesh_hash":"observed-hash",
                "radius_world":0.01,"points":[{"triangle":4,"barycentric":[0.2,0.3,0.5],"pressure":0.6}],
                "reach":{"same_component":false,"normal_min_dot":-1,"depth_radius":2}}}}),
        ),
    ];
    for (method, params) in cases {
        let expected = params.clone();
        let owner = Owner::new(move |request, _, root| {
            assert_eq!(request.method, method);
            assert_eq!(request.params, expected);
            if method == "input.send" {
                let mut editor = texture_workshop::app::Workbench::demo()?;
                let response = editor.handle_agent(method, request.params.clone(), root)?;
                assert_eq!(response["queued"], 4);
                assert_eq!(editor.session.revision, 0);
            }
            Ok(json!({"forwarded":true}))
        });
        let path = owner.root.join("request.json");
        std::fs::write(&path, serde_json::to_vec(&params).unwrap()).unwrap();
        let output = owner.run(
            &["call", method, "--params-file", path.to_str().unwrap()],
            String::new(),
        );
        assert!(output.status.success());
        assert_eq!(lines(&output)[0]["result"]["forwarded"], true);
    }
}

#[test]
fn stream_correlates_and_recovers_without_retrying_or_inventing_revisions() {
    let owner = Owner::new(|r, editor, root| editor.command(&r.method, r.params.clone(), root));
    let output = owner.run(
        &["stream"],
        [
            "\n",
            "{\"id\":\"first\",\"method\":\"project.get\",\"params\":{}}\n",
            "{\"id\":2,\"method\":\"project.get\",\"params\":{},\"extra\":true}\n",
            "{bad json}\n",
            "{\"id\":3,\"method\":\"history.undo\",\"params\":{\"expected_revision\":999}}\n",
            "{\"id\":4,\"method\":\"project.get\",\"params\":{}}",
        ]
        .concat(),
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let rows = lines(&output);
    assert_eq!(rows.len(), 5);
    assert_eq!(rows[0]["id"], "first");
    assert_eq!(rows[0]["result"]["revision"], 0);
    assert_eq!(rows[1]["id"], 2);
    assert_eq!(rows[1]["ok"], false);
    assert_eq!(rows[2]["id"], Value::Null);
    assert_eq!(rows[2]["ok"], false);
    assert_eq!(rows[3]["id"], 3);
    assert_eq!(rows[3]["error_code"], "revision_conflict");
    assert_eq!(rows[4]["id"], 4);
    assert_eq!(rows[4]["result"]["revision"], 0);
}

#[test]
fn stream_validates_envelopes_and_drains_overlong_lines_before_forwarding() {
    let owner = Owner::new(|r, _, _| {
        assert_eq!(r.method, "valid");
        Ok(json!({"accepted":true}))
    });
    let invalid = [
        json!({"method":"valid","params":{}}),
        json!({"id":null,"method":"valid","params":{}}),
        json!({"id":1.5,"method":"valid","params":{}}),
        json!({"id":true,"method":"valid","params":{}}),
        json!({"id":[],"method":"valid","params":{}}),
        json!({"id":5,"method":"","params":{}}),
        json!({"id":6,"method":42,"params":{}}),
        json!({"id":7,"method":"valid"}),
        json!({"id":8,"method":"valid","params":[]}),
    ];
    let mut input = invalid.iter().map(|v| format!("{v}\n")).collect::<String>();
    input.push_str(&"x".repeat(4_000_010));
    input.push('\n');
    input.push_str(" \r\n{\"id\":9,\"method\":\"valid\",\"params\":{}}\n");
    let output = owner.run(&["stream"], input);
    assert!(output.status.success());
    let rows = lines(&output);
    assert_eq!(rows.len(), invalid.len() + 2);
    for row in &rows[..rows.len() - 1] {
        assert_eq!(row["ok"], false);
    }
    assert_eq!(rows[invalid.len()]["error_code"], "resource_limit");
    assert_eq!(rows.last().unwrap()["result"]["accepted"], true);
    assert!(owner.run(&["stream"], "\n \r\n".into()).stdout.is_empty());
}

#[test]
fn wait_polls_job_status_and_keeps_one_shot_compatible() {
    let mut polls = 0;
    let mut release = None;
    let owner = Owner::new(move |r, editor, root| {
        if r.method == "project.get" {
            assert!(polls >= 2, "completion should require polling");
            return editor.command(&r.method, r.params.clone(), root);
        }
        assert_eq!(r.method, "job.status");
        if polls == 0 {
            let (sender, receiver) = std::sync::mpsc::channel::<()>();
            release = Some(sender);
            let id = editor
                .jobs
                .submit(0, "test-output".into(), move || {
                    receiver
                        .recv_timeout(Duration::from_secs(10))
                        .map_err(|error| error.to_string())?;
                    Ok(())
                })
                .unwrap();
            assert_eq!(id, 1);
        }
        polls += 1;
        let status = editor.command(&r.method, r.params.clone(), root);
        if polls == 2 {
            release.take().unwrap().send(()).unwrap();
        }
        status
    });
    let output = owner.run(
        &["wait", "--job", "1", "--timeout-ms", "2000"],
        String::new(),
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(lines(&output)[0]["result"]["state"], "complete");
    let output = owner.run(&["call", "project.get"], String::new());
    assert!(output.status.success());
    assert_eq!(lines(&output)[0]["result"]["revision"], 0);
}

#[test]
fn wait_errors_and_cancellation_are_failures() {
    for state in ["error", "cancelled", "unexpected"] {
        let owner =
            Owner::new(move |_, _, _| Ok(json!({"id":12,"state":state,"error":"fixture failed"})));
        let output = owner.run(
            &["wait", "--job", "12", "--timeout-ms", "2000"],
            String::new(),
        );
        assert!(!output.status.success());
        let rows = lines(&output);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["ok"], false);
    }
}

#[test]
fn wait_deadline_includes_rpc_time_and_rejects_unbounded_values() {
    let received = std::sync::Arc::new(std::sync::Mutex::new(None));
    let received_by_owner = received.clone();
    let owner = Owner::new(move |_, _, _| {
        *received_by_owner.lock().unwrap() = Some(Instant::now());
        std::thread::sleep(Duration::from_millis(600));
        Ok(json!({"id":12,"state":"running"}))
    });
    let output = owner.run(
        &["wait", "--job", "12", "--timeout-ms", "80"],
        String::new(),
    );
    assert!(
        received
            .lock()
            .unwrap()
            .expect("job status must reach owner")
            .elapsed()
            < Duration::from_millis(500),
        "RPC exceeded client deadline"
    );
    assert!(!output.status.success());
    assert_eq!(lines(&output)[0]["error_code"], "timeout");
    for value in ["0", "-1", "18446744073709551615", "no"] {
        assert!(
            !owner
                .run(
                    &["wait", "--job", "12", "--timeout-ms", value],
                    String::new()
                )
                .status
                .success()
        );
    }
}

#[test]
fn wait_running_job_expires_and_transport_errors_fail() {
    let owner = Owner::new(|_, _, _| Ok(json!({"id":12,"state":"running"})));
    let output = owner.run(
        &["wait", "--job", "12", "--timeout-ms", "120"],
        String::new(),
    );
    assert!(!output.status.success());
    assert_eq!(lines(&output)[0]["error_code"], "timeout");
    let owner = Owner::new(|_, _, _| Err("Unknown job".into()));
    let output = owner.run(
        &["wait", "--job", "12", "--timeout-ms", "1000"],
        String::new(),
    );
    assert!(!output.status.success());
    assert_eq!(lines(&output)[0]["error"], "Unknown job");
}

#[test]
fn stream_flushes_each_reply_while_stdin_is_still_open() {
    use std::io::BufRead;
    let owner = Owner::new(|_, _, _| Ok(json!({"ready":true})));
    let mut child = Command::new(env!("CARGO_BIN_EXE_texture-workshop"))
        .args(["agent", "--session"])
        .arg(owner.root.join("session.json"))
        .arg("stream")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let (send, receive) = std::sync::mpsc::channel();
    let reader = std::thread::spawn(move || {
        for line in std::io::BufReader::new(stdout).lines() {
            send.send(line.unwrap()).unwrap();
        }
    });
    for id in ["live-first", "live-second"] {
        writeln!(stdin, "{}", json!({"id":id,"method":"read","params":{}})).unwrap();
        stdin.flush().unwrap();
        let line = match receive.recv_timeout(Duration::from_secs(3)) {
            Ok(line) => line,
            Err(error) => {
                let _ = child.kill();
                panic!("No flushed reply: {error}");
            }
        };
        assert!(!line.contains(&owner.secret));
        let row: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(row["id"], id);
        assert_eq!(row["result"]["ready"], true);
    }
    drop(stdin);
    assert!(child.wait().unwrap().success());
    reader.join().unwrap();
}
