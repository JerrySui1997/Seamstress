use serde_json::{Value, json};
use std::{
    io::Read,
    path::PathBuf,
    process::{Command, Stdio},
    time::{Duration, Instant},
};
use texture_workshop::{document::Document, session::EditorSession};

struct OfflineProcess {
    root: PathBuf,
}

impl OfflineProcess {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "tw-cli-schema-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&root).unwrap();
        Self { root }
    }

    fn entrypoint(&self, args: &[&str]) -> std::process::Output {
        let mut child = Command::new(env!("CARGO_BIN_EXE_texture-workshop"))
            .args(args)
            .current_dir(&self.root)
            .env("APPDATA", self.root.join("profile/roaming"))
            .env("LOCALAPPDATA", self.root.join("profile/local"))
            .env("HOME", self.root.join("profile/home"))
            .env("XDG_CONFIG_HOME", self.root.join("profile/config"))
            .env("XDG_CACHE_HOME", self.root.join("profile/cache"))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // Full schema output can exceed the OS pipe capacity. Drain it while
        // retaining the startup deadline for both compact and full discovery.
        let stdout = child.stdout.take().unwrap();
        let stderr = child.stderr.take().unwrap();
        fn drain(mut reader: impl Read + Send + 'static) -> std::thread::JoinHandle<Vec<u8>> {
            std::thread::spawn(move || {
                let mut bytes = Vec::new();
                reader.read_to_end(&mut bytes).unwrap();
                bytes
            })
        }
        let stdout = drain(stdout);
        let stderr = drain(stderr);
        let started = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if started.elapsed() < Duration::from_secs(10) => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                status => {
                    let _ = child.kill();
                    let _ = child.wait();
                    panic!(
                        "CLI entry point failed to exit within 10 seconds: {args:?}; status: {status:?}; stderr: {:?}",
                        String::from_utf8_lossy(&stderr.join().unwrap())
                    );
                }
            }
        };
        let output = std::process::Output {
            status,
            stdout: stdout.join().unwrap(),
            stderr: stderr.join().unwrap(),
        };
        assert_eq!(
            std::fs::read_dir(&self.root).unwrap().count(),
            0,
            "Offline/help/invalid invocation created workspace, session or profile files: {args:?}"
        );
        output
    }

    fn run(&self, args: &[&str]) -> (std::process::Output, Value) {
        let mut invocation = vec!["agent"];
        invocation.extend_from_slice(args);
        let output = self.entrypoint(&invocation);
        assert_eq!(
            String::from_utf8_lossy(&output.stdout).lines().count(),
            1,
            "expected one JSON envelope; stderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let response: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(response["source"], "local_binary");
        (output, response)
    }
}

impl Drop for OfflineProcess {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.root).unwrap();
    }
}

#[test]
fn agent_can_discover_and_explain_commands_with_bounded_output() {
    let process = OfflineProcess::new();
    for (phrase, method) in [
        ("change layer opacity", "asset.layer.update"),
        ("hide layer", "asset.layer.update"),
        ("UV brush stroke", "paint.stroke"),
        ("capture material preview", "asset.capture"),
        ("export normal map", "asset.export"),
        ("analyze reconstruction", "reconstruction.analyze"),
    ] {
        let (output, discovery) = process.run(&["find", phrase]);
        assert!(output.status.success(), "{discovery}");
        assert!(output.stdout.len() <= 2048);
        assert!(
            discovery["result"]["matches"]
                .as_array()
                .unwrap()
                .iter()
                .take(3)
                .any(|item| item["method"] == method),
            "{discovery}"
        );
    }
    let (output, result) = process.run(&["find", "asset.layer.update"]);
    assert!(output.status.success());
    assert_eq!(
        result["result"]["matches"][0]["method"],
        "asset.layer.update"
    );
    let (output, result) = process.run(&["explain", "asset.layer.update", "--field", "opacity"]);
    assert!(output.status.success(), "{result}");
    assert!(output.stdout.len() <= 4096);
    let explanation = &result["result"]["routes"][0];
    assert_eq!(explanation["fields"]["opacity"]["minimum"], 0);
    assert_eq!(explanation["fields"]["opacity"]["maximum"], 1);
    assert!(
        explanation["required"]
            .as_array()
            .unwrap()
            .contains(&json!("expected_revision"))
    );
    let params = &explanation["example"]["params"];
    assert!(params["opacity"].is_number());
    texture_workshop::session::schema::validate_parameters("asset.layer.update", params, false)
        .unwrap();
    let (output, result) = process.run(&["explain", "paint.stroke", "--example", "basic-uv"]);
    assert!(output.status.success(), "{result}");
    assert!(output.stdout.len() <= 4096);
    assert_eq!(
        result["result"]["routes"][0]["example"]["params"]["stroke"]["path"]["space"],
        "uv"
    );
    let (output, result) = process.run(&[
        "explain",
        "asset.layer.update",
        "--field",
        "channel_mixing.roughness.opacity",
    ]);
    assert!(output.status.success(), "{result}");
    assert_eq!(
        result["result"]["routes"][0]["fields"]["channel_mixing.roughness.opacity"]["default"],
        1
    );
    let (output, result) = process.run(&["explain", "paint.stroke", "--field", "stroke.typo"]);
    assert!(!output.status.success());
    assert_eq!(result["error_code"], "invalid_request");
    let (output, result) = process.run(&["find", "unlikelyuniqueword"]);
    assert!(output.status.success());
    assert_eq!(result["result"]["matches"], json!([]));
    assert!(!result["result"]["families"].as_array().unwrap().is_empty());
}

#[test]
fn legacy_discovery_describes_reconstruction_targets_and_native_pressure() {
    let process = OfflineProcess::new();
    for method in [
        "reconstruction.get",
        "reconstruction.status",
        "reconstruction.regions",
        "reconstruction.edit",
        "reconstruction.analyze",
        "reconstruction.generate",
        "reconstruction.cancel",
        "reconstruction.settings",
        "reconstruction.repair",
        "reconstruction.enable",
        "reconstruction.import",
        "reconstruction.remove_map",
    ] {
        let (output, result) = process.run(&["explain", method, "--field", "layer_id"]);
        assert!(output.status.success(), "{result}");
        let route = &result["result"]["routes"][0];
        assert_eq!(route["route"], "native");
        assert_eq!(route["fields"]["layer_id"]["minimum"], 1);
        let required = route["required"].as_array().unwrap();
        assert!(!required.contains(&json!("layer_id")));
        assert_eq!(
            required.contains(&json!("expected_revision")),
            !route["read_only"].as_bool().unwrap()
        );
    }
    let (output, result) = process.run(&["explain", "input.send", "--field", "events.[].force"]);
    assert!(output.status.success(), "{result}");
    let route = &result["result"]["routes"][0];
    assert_eq!(route["fields"]["events.[].force"]["minimum"], 0);
    assert_eq!(route["fields"]["events.[].force"]["maximum"], 1);
    let (output, result) = process.run(&[
        "explain",
        "reconstruction.settings",
        "--field",
        "settings.surface.prototype.control.[].[]",
    ]);
    assert!(output.status.success(), "{result}");
    let route = &result["result"]["routes"][0];
    assert_eq!(
        route["fields"]["settings.surface.prototype.control.[].[]"]["maximum"],
        10
    );
}

#[test]
fn process_help_and_invalid_native_options_leave_workspace_and_profiles_untouched() {
    let process = OfflineProcess::new();
    for (args, success) in [
        (vec!["--help"], true),
        (vec!["agent", "--help"], true),
        (vec!["serve", "--help"], true),
        (vec!["--project", "missing.twproj"], false),
        (vec!["--workspace"], false),
        (vec!["--mcp"], false),
        (vec!["--write-integrations", "unused"], false),
    ] {
        let output = process.entrypoint(&args);
        assert_eq!(output.status.success(), success, "{args:?}: {output:?}");
        assert_eq!(
            std::fs::read_dir(&process.root).unwrap().count(),
            0,
            "Help/invalid arguments created a session or initialized preferences: {args:?}"
        );
        if success {
            let help = String::from_utf8_lossy(&output.stdout);
            assert_eq!(help.lines().next(), Some("Seamstress"));
            assert!(help.contains("texture-workshop agent schema"));
            assert!(output.stderr.is_empty());
        } else {
            assert!(output.stdout.is_empty());
            assert!(String::from_utf8_lossy(&output.stderr).contains("--help"));
        }
    }
}

#[test]
fn malformed_agent_and_serve_invocations_do_not_initialize_hosts_or_read_input_files() {
    let process = OfflineProcess::new();
    for args in [
        vec![
            "agent",
            "--session",
            "never-read.json",
            "call",
            "asset.layer.add",
            "--params-file",
            "never-read-params.json",
            "--misspelled",
        ],
        vec![
            "agent",
            "--session",
            "never-read.json",
            "call",
            "project.get",
            "extra",
        ],
        vec![
            "agent",
            "--session",
            "never-read.json",
            "--session",
            "other.json",
            "call",
            "project.get",
        ],
        vec![
            "agent",
            "--session",
            "never-read.json",
            "call",
            "project.get",
            "--job",
            "1",
        ],
        vec![
            "agent",
            "--session",
            "never-read.json",
            "stream",
            "--params-file",
            "never-read-params.json",
        ],
        vec![
            "agent",
            "--session",
            "never-read.json",
            "wait",
            "--job",
            "0",
            "--timeout-ms",
            "1",
        ],
        vec![
            "agent",
            "--session",
            "never-read.json",
            "wait",
            "--job",
            "1",
            "--timeout-ms",
            "86400001",
        ],
        vec!["serve", "--headless", "--workspace", ".", "--misspelled"],
        vec![
            "serve",
            "--headless",
            "--workspace",
            ".",
            "--project",
            "never-read.twproj",
            "extra",
        ],
        vec![
            "serve",
            "--headless",
            "--workspace",
            ".",
            "--session",
            "a.json",
            "--session",
            "b.json",
        ],
        vec!["serve", "--headless", "--workspace", ".", "--project"],
        vec!["serve", "--headless", "--workspace", ".", "--headless"],
        vec![
            "serve",
            "--headless",
            "--workspace",
            ".",
            "--read-only",
            "--read-only",
        ],
        vec!["serve", "--headless", "--workspace", ".", "--job", "1"],
    ] {
        let output = process.entrypoint(&args);
        assert!(
            !output.status.success(),
            "Accepted malformed invocation: {args:?}"
        );
        if args[0] == "agent" {
            let response: Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(response["ok"], false);
            assert_eq!(response["error_code"], "invalid_request");
            assert!(
                response["error"]
                    .as_str()
                    .unwrap()
                    .starts_with("Invalid agent invocation:")
            );
        } else {
            assert!(output.stdout.is_empty());
            assert!(
                String::from_utf8_lossy(&output.stderr).starts_with("Invalid serve invocation:")
            );
        }
    }
}

#[test]
fn brush_preset_discovery_exposes_guards_and_transaction_exclusion_offline() {
    let process = OfflineProcess::new();
    for method in [
        "paint.tool.get",
        "paint.preset.list",
        "paint.preset.get",
        "paint.preset.save",
        "paint.preset.apply",
    ] {
        let (output, response) = process.run(&["schema", method]);
        assert!(output.status.success());
        let schema = &response["result"];
        assert_eq!(schema["method"], method);
        assert_eq!(schema["output_schema_status"], "complete");
        assert_eq!(schema["availability"]["requires_gpu"], false);
        assert_eq!(schema["availability"]["transaction_member"], false);
        if method == "paint.preset.apply" {
            for field in [
                "expected_revision",
                "expected_tool_generation",
                "preset_sha256",
                "texture_set_id",
                "layer_id",
            ] {
                assert!(
                    schema["input_schema"]["required"]
                        .as_array()
                        .unwrap()
                        .contains(&json!(field))
                );
            }
        }
    }
}

#[test]
fn schema_reads_one_shared_contract_without_starting_a_session() {
    let process = OfflineProcess::new();
    let (output, response) = process.run(&["schema", "paint.stroke"]);
    assert!(output.status.success());
    assert!(output.stderr.is_empty());
    assert_eq!(response["ok"], true);
    let mut editor = EditorSession::new(Document::default());
    let shared = editor
        .command(
            "capabilities.schema",
            json!({"command":"paint.stroke"}),
            &process.root,
        )
        .unwrap();
    assert_eq!(response["result"], shared);
    assert_eq!(response["result"]["metadata_version"], 1);
    assert_eq!(
        response["result"]["input_schema"]["properties"]["mask"]["default"],
        false
    );
    assert_eq!(
        response["result"]["input_schema"]["$defs"]["stroke"]["oneOf"][0]["properties"]["brush"]["properties"]
            ["radius"]["x-unit"],
        "reference_texels"
    );
}

#[test]
fn schema_defaults_to_bounded_discovery_of_all_shared_commands() {
    let process = OfflineProcess::new();
    let (output, response) = process.run(&["schema"]);
    assert!(output.status.success());
    assert!(output.stderr.is_empty());
    assert_eq!(response["ok"], true);
    let descriptions = response["result"].as_object().unwrap();
    let mut editor = EditorSession::new(Document::default());
    let capabilities = editor
        .command("capabilities.get", json!({}), &process.root)
        .unwrap();
    let methods = capabilities["methods"].as_array().unwrap();
    assert_eq!(descriptions.len(), methods.len());
    for method in methods.iter().map(|method| method.as_str().unwrap()) {
        let shared = editor
            .command(
                "capabilities.schema",
                json!({"command":method}),
                &process.root,
            )
            .unwrap();
        assert_eq!(descriptions[method], shared, "{method}");
    }
    assert_eq!(
        descriptions["asset.export"]["availability"]["requires_gpu"],
        true
    );
    assert!(
        output.stdout.len() < 2_000_000,
        "full discovery must remain well inside the bridge's 4 MB envelope limit"
    );
}

#[test]
fn schema_rejects_unknown_commands_and_misplaced_arguments_as_json_failures() {
    let process = OfflineProcess::new();
    for args in [
        vec!["schema", "future.graph"],
        vec!["schema", "future.gpu"],
        vec!["schema", "future.read-only"],
        vec!["schema", "future.cancelled"],
        vec!["schema", "future.limit"],
        vec!["schema", ""],
        vec!["schema", "   "],
        vec!["schema", "--help"],
        vec!["schema", "--session", "missing.json"],
        vec!["schema", "paint.stroke", "--session", "missing.json"],
        vec!["schema", "paint.stroke", "--params-file", "missing.json"],
        vec!["schema", "paint.stroke", "project.get"],
    ] {
        let (output, response) = process.run(&args);
        assert!(!output.status.success(), "{args:?}");
        assert_eq!(response["ok"], false, "{args:?}");
        assert_eq!(response["error_code"], "invalid_request", "{args:?}");
        assert!(response["error"].as_str().is_some_and(|s| !s.is_empty()));
        assert!(response.get("result").is_none());
    }
}
