//! Independent deterministic service lifecycle and archive-publication fixtures.
use super::*;
use crate::bridge::Request;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::PathBuf;

fn fixture() -> (EditorSession, Value) {
    let (session, _, request) = super::tests::fixture();
    let params = json!({"session_id":session.session_id,"request_id":"a-original",
        "expected_revision":0,"texture_set_id":1,"layer_id":3,"request":request});
    (session, params)
}

fn submit(
    session: &mut EditorSession,
    method: &str,
    params: Value,
) -> mpsc::Receiver<Result<Value, String>> {
    let (reply, receiver) = mpsc::channel();
    session.defer_stabilized_paint(
        Request {
            prepared_identity: None,
            method: method.into(),
            params,
            reply: reply.into(),
            expires_at: Instant::now() + Duration::from_secs(10),
        },
        std::env::current_dir().unwrap(),
    );
    receiver
}

fn submit_shared(
    session: &mut EditorSession,
    params: Value,
) -> mpsc::Receiver<crate::bridge::SharedReply> {
    let (reply, receiver) = crate::bridge::reply_channel();
    session.defer_stabilized_paint(
        Request {
            prepared_identity: None,
            method: "paint.stabilized_stroke".into(),
            params,
            reply,
            expires_at: Instant::now() + Duration::from_secs(10),
        },
        std::env::current_dir().unwrap(),
    );
    receiver
}
fn finish(
    session: &mut EditorSession,
    receiver: &mpsc::Receiver<Result<Value, String>>,
) -> Result<Value, String> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        session.poll_stabilized_paint();
        match receiver.try_recv() {
            Ok(result) => return result,
            Err(mpsc::TryRecvError::Disconnected) => panic!("reply disconnected before retirement"),
            Err(mpsc::TryRecvError::Empty) => {}
        }
        assert!(
            Instant::now() < deadline,
            "worker failed to retire within fixture bound"
        );
        thread::yield_now();
    }
}

fn retire(session: &mut EditorSession) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while session.stabilized_paint.pending.is_some() {
        session.poll_stabilized_paint();
        assert!(
            Instant::now() < deadline,
            "worker failed to retire within fixture bound"
        );
        thread::yield_now();
    }
}

fn wait_for_retained_bytes(budget: &ScratchBudget, expected: usize) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while budget.retained_bytes() != expected {
        assert!(
            Instant::now() < deadline,
            "reply-body destruction did not reach {expected} retained bytes within fixture bound"
        );
        thread::yield_now();
    }
}
fn status(session: &mut EditorSession, id: &str) -> Value {
    session
        .preparation_command("paint.preparation.status", &json!({"target_request_id":id}))
        .unwrap()
}

fn execute(session: &mut EditorSession, method: &str, params: Value) -> Result<Value, String> {
    let receiver = submit(session, method, params);
    finish(session, &receiver)
}

fn archive(document: &Document, name: &str) -> PathBuf {
    static SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let run = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let directory = std::env::current_dir()
        .unwrap()
        .join("outputs/artist-agent-stabilization-lifecycle-fixtures-20261116-01/runtime")
        .join(format!(
            "{}-{run}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
    std::fs::create_dir_all(&directory).unwrap();
    let path = directory.join(format!("{name}.twproj"));
    asset::archive::save_new(&path, document).unwrap();
    path
}

fn open_params(session: &EditorSession, path: &std::path::Path, id: &str) -> Value {
    json!({"session_id":session.session_id,"request_id":id,"expected_revision":session.revision,"path":path})
}

#[test]
fn receipt_survives_summary_eviction_and_unknown_status_is_truthful() {
    let (mut session, params) = fixture();
    let original = execute(&mut session, "paint.stabilized_stroke", params.clone()).unwrap();
    for index in 0..64 {
        let page = json!({"session_id":session.session_id,"request_id":format!("page-{index:03}"),
            "texture_set_id":1,"layer_id":3,"limit":1});
        execute(&mut session, "paint.strokes", page).unwrap();
    }
    assert_eq!(session.stabilized_paint.summaries.len(), 64);
    assert!(
        !session
            .stabilized_paint
            .summaries
            .contains_key("a-original")
    );
    let recovered = status(&mut session, "a-original");
    assert_eq!(recovered["state"], "complete");
    assert_eq!(recovered["receipt_available"], true);
    assert_eq!(recovered["receipt_evicted"], false);
    assert_eq!(recovered["source_revision"], 0);
    assert_eq!(recovered["committed_revision"], 1);
    assert_eq!(recovered["result"], original);
    assert_eq!(
        execute(&mut session, "paint.stabilized_stroke", params).unwrap(),
        original
    );
    assert_eq!(session.revision, 1);
    assert_eq!(session.history.counts(), (1, 0));
    let unknown = status(&mut session, "never-admitted");
    assert_eq!(unknown["state"], "unknown");
    assert_eq!(unknown["receipt_available"], false);
    assert_eq!(unknown["receipt_evicted"], false);
    for field in ["result", "error", "committed_revision", "method"] {
        assert!(unknown.get(field).is_none());
    }
}

#[test]
fn ordinary_receipt_churn_preserves_evicted_summary_and_rejects_retry() {
    let (mut session, params) = fixture();
    execute(&mut session, "paint.stabilized_stroke", params.clone()).unwrap();
    let root = std::env::current_dir().unwrap();
    for index in 0..512 {
        session
            .command(
                "project.get",
                json!({"session_id":session.session_id,
            "request_id":format!("z-ordinary-{index:03}")}),
                &root,
            )
            .unwrap();
    }
    assert_eq!(session.receipts.len(), 512);
    assert!(!session.receipts.contains_key("a-original"));
    assert!(
        session
            .stabilized_paint
            .summaries
            .contains_key("a-original")
    );
    let observed = status(&mut session, "a-original");
    assert_eq!(observed["state"], "complete");
    assert_eq!(observed["receipt_available"], false);
    assert_eq!(observed["receipt_evicted"], true);
    assert!(observed.get("result").is_none());
    assert!(observed.get("error").is_none());
    assert!(
        execute(&mut session, "paint.stabilized_stroke", params)
            .unwrap_err()
            .contains("evicted")
    );
    assert_eq!(session.revision, 1);
    assert_eq!(session.history.counts(), (1, 0));
}

#[test]
fn thirty_two_same_identity_waiters_share_one_commit_and_busy_rejects_others() {
    let (mut session, params) = fixture();
    let mut hold = session.acceptance_stabilized_gate.arm();
    let first = submit(&mut session, "paint.stabilized_stroke", params.clone());
    hold.wait_entered(Duration::from_secs(3)).unwrap();
    let mut waiters = vec![first];
    for _ in 1..32 {
        waiters.push(submit(
            &mut session,
            "paint.stabilized_stroke",
            params.clone(),
        ));
    }
    let pending = session.stabilized_paint.pending.as_ref().unwrap();
    let api = pending.api.as_ref().unwrap();
    assert_eq!(api.waiter_count_for_test(), 32);
    assert!(!api.has_waiter_payloads_for_test());
    let overflow = submit(&mut session, "paint.stabilized_stroke", params.clone());
    assert!(
        overflow
            .recv_timeout(Duration::from_secs(1))
            .unwrap()
            .unwrap_err()
            .contains("busy")
    );
    let mut other = params.clone();
    other["request_id"] = json!("another-command");
    assert!(
        submit(&mut session, "paint.stabilized_stroke", other)
            .recv_timeout(Duration::from_secs(1))
            .unwrap()
            .unwrap_err()
            .contains("busy")
    );
    let mut conflict = params;
    conflict["request"]["settings"]["distance"] = json!(7);
    assert!(
        submit(&mut session, "paint.stabilized_stroke", conflict)
            .recv_timeout(Duration::from_secs(1))
            .unwrap()
            .unwrap_err()
            .contains("different command")
    );
    hold.release();
    let result = finish(&mut session, &waiters[0]).unwrap();
    for waiter in &waiters[1..] {
        assert_eq!(
            waiter
                .recv_timeout(Duration::from_secs(1))
                .unwrap()
                .unwrap(),
            result
        );
    }
    assert_eq!(session.revision, 1);
    assert_eq!(session.history.counts(), (1, 0));
}

#[test]
fn fixed_operation_deadline_cancels_before_publication_without_extending_on_retry() {
    let (mut session, params) = fixture();
    let before = session.document.clone();
    let mut hold = session.acceptance_stabilized_gate.arm();
    let admitted_before = Instant::now();
    let first = submit(&mut session, "paint.stabilized_stroke", params.clone());
    let admitted_after = Instant::now();
    let deadline = session.stabilized_paint.pending.as_ref().unwrap().deadline;
    assert!(deadline >= admitted_before + Duration::from_secs(120));
    assert!(deadline <= admitted_after + Duration::from_secs(120));
    hold.wait_entered(Duration::from_secs(3)).unwrap();
    let retry = submit(&mut session, "paint.stabilized_stroke", params);
    assert_eq!(
        session.stabilized_paint.pending.as_ref().unwrap().deadline,
        deadline
    );
    session.stabilized_paint.pending.as_mut().unwrap().deadline = Instant::now();
    session.poll_stabilized_paint();
    assert_eq!(status(&mut session, "a-original")["state"], "retiring");
    assert_eq!(session.document, before);
    hold.release();
    let error = finish(&mut session, &first).unwrap_err();
    assert!(error.contains("deadline"));
    assert_eq!(
        retry
            .recv_timeout(Duration::from_secs(1))
            .unwrap()
            .unwrap_err(),
        error
    );
    assert_eq!(status(&mut session, "a-original")["state"], "cancelled");
    assert_eq!(session.history.counts(), (0, 0));
    assert_eq!(session.revision, 0);
    assert_eq!(session.document, before);
}

#[test]
fn archive_v4_and_v5_open_alias_reuse_writer_and_exact_saved_hash() {
    for resolved in [false, true] {
        let (mut source, params) = fixture();
        if resolved {
            execute(&mut source, "paint.stabilized_stroke", params).unwrap();
        }
        assert_eq!(
            asset::archive::project_version(source.document.asset.as_ref().unwrap()),
            if resolved { 5 } else { 4 }
        );
        let path = archive(&source.document, "compatible");
        let expected_hash = format!("{:x}", Sha256::digest(std::fs::read(&path).unwrap()));
        let mut session = EditorSession::new(Document::default());
        let params = open_params(&session, &path, "open-1");
        assert!(session.requires_stabilized_preparation("project.open", &params));
        let mut hold = session.acceptance_stabilized_gate.arm();
        let receiver = submit(&mut session, "project.open", params);
        hold.wait_entered(Duration::from_secs(3)).unwrap();
        assert_eq!(session.revision, 0);
        assert!(session.document.asset.is_none());
        hold.release();
        finish(&mut session, &receiver).unwrap();
        assert_eq!(session.document, source.document);
        assert_eq!(session.lease.as_ref().unwrap().saved_hash, expected_hash);
        assert_eq!(session.history.counts(), (0, 0));
        assert_eq!(session.brush_document_epoch(), 1);
        let mut reopened = source.document.clone();
        reopened.name = "externally replaced valid archive".into();
        std::fs::write(&path, asset::archive::encode(&reopened).unwrap()).unwrap();
        let refreshed_hash = format!("{:x}", Sha256::digest(std::fs::read(&path).unwrap()));
        assert_ne!(refreshed_hash, expected_hash);
        let params = open_params(&session, &path, "alias-2");
        execute(&mut session, "project.load", params).unwrap();
        assert_eq!(session.revision, 2);
        assert_eq!(session.brush_document_epoch(), 2);
        assert_eq!(session.document, reopened);
        assert_eq!(session.lease.as_ref().unwrap().saved_hash, refreshed_hash);
        assert!(asset::archive::ProjectLease::acquire_for_load(&path).is_err());
        let mut reader = EditorSession::new(Document::default());
        let mut params = open_params(&reader, &path, "reader");
        params["read_only"] = json!(true);
        execute(&mut reader, "project.open", params).unwrap();
        assert!(reader.read_only);
        assert!(reader.lease.is_none());
        assert_eq!(reader.document, reopened);
        let mut blocked = EditorSession::new(Document::default());
        let params = open_params(&blocked, &path, "writer-conflict");
        assert!(execute(&mut blocked, "project.open", params).is_err());
        assert_eq!(blocked.revision, 0);
        assert!(blocked.document.asset.is_none());
    }
}

#[test]
fn rejected_archive_publication_preserves_history_draft_document_and_writer_lease() {
    for failure in ["cancel", "stale", "corrupt"] {
        let (source, _) = fixture();
        let old_path = archive(&source.document, "old");
        let new_path = archive(&source.document, "new");
        let (mut session, _) = fixture();
        let params = open_params(&session, &old_path, "initial-open");
        execute(&mut session, "project.open", params).unwrap();
        session
            .edit(session.revision, |document| {
                document.name = "working edit".into();
                Ok(())
            })
            .unwrap();
        let snapshot = session.brush_tool_snapshot(1, 3).unwrap();
        let mut settings = snapshot.settings;
        settings.brush.radius = 23.;
        session
            .update_brush_tool(snapshot.binding, snapshot.tool_generation, settings)
            .unwrap();
        if failure == "corrupt" {
            std::fs::write(&new_path, b"invalid archive").unwrap();
        }
        let before = session.document.clone();
        let counts = session.history.counts();
        let epoch = session.brush_document_epoch();
        let draft = serde_json::to_value(session.brush_tool_snapshot(1, 3).unwrap()).unwrap();
        let saved_hash = session.lease.as_ref().unwrap().saved_hash.clone();
        let params = open_params(&session, &new_path, "rejected-open");
        let mut hold = session.acceptance_stabilized_gate.arm();
        let receiver = submit(&mut session, "project.load", params);
        hold.wait_entered(Duration::from_secs(3)).unwrap();
        if failure == "cancel" {
            session.preparation_command("paint.preparation.cancel", &json!({"target_request_id":"rejected-open","expected_revision":session.revision})).unwrap();
        }
        if failure == "stale" {
            // Simulate another owner publication after worker capture, without changing authored data.
            session.revision += 1;
        }
        let revision = session.revision;
        hold.release();
        assert!(finish(&mut session, &receiver).is_err());
        assert_eq!(
            status(&mut session, "rejected-open")["state"],
            match failure {
                "cancel" => "cancelled",
                "stale" => "conflict",
                _ => "error",
            }
        );
        assert_eq!(session.document, before);
        assert_eq!(session.history.counts(), counts);
        assert_eq!(session.revision, revision);
        assert_eq!(session.brush_document_epoch(), epoch);
        assert_eq!(
            serde_json::to_value(session.brush_tool_snapshot(1, 3).unwrap()).unwrap(),
            draft
        );
        assert_eq!(
            session.lease.as_ref().unwrap().path,
            std::fs::canonicalize(&old_path).unwrap()
        );
        assert_eq!(session.lease.as_ref().unwrap().saved_hash, saved_hash);
        assert!(asset::archive::ProjectLease::acquire_for_load(&old_path).is_err());
        assert!(asset::archive::ProjectLease::acquire_for_load(&new_path).is_ok());
    }
}

#[test]
fn generated_provenance_survives_redo_then_evicts_oldest_and_clears_on_open() {
    let (mut session, params) = fixture();
    execute(&mut session, "paint.stabilized_stroke", params.clone()).unwrap();
    let first = session.stabilized_paint.generated.front().unwrap().clone();
    assert!(session.undo(1).unwrap());
    assert!(session.stabilized_paint.generated.contains(&first));
    assert!(session.redo(2).unwrap());
    assert!(session.stabilized_paint.generated.contains(&first));
    let saved = archive(&session.document, "provenance");
    let layer = session
        .document
        .asset
        .as_ref()
        .unwrap()
        .layer(1, 3)
        .unwrap();
    let MaterialOperation::Paint { strokes, .. } = &layer.operation else {
        panic!("paint fixture")
    };
    let original = strokes[0].clone();
    let original_digest = api::stroke_digest(&original).unwrap();
    // Populate the capacity boundary with distinct typed digests. The next insertion
    // exercises the actual successful worker-publication eviction path.
    for seed in 1..4096 {
        let mut stroke = original.clone();
        stroke.brush.seed = seed;
        session
            .stabilized_paint
            .generated
            .push_back(api::Generated::new(1, 3, false, &stroke).unwrap());
    }
    assert_eq!(session.stabilized_paint.generated.len(), 4096);
    let second = session.stabilized_paint.generated[1].clone();
    let mut next = params.clone();
    next["request_id"] = json!("newest");
    next["expected_revision"] = json!(3);
    next["request"]["brush"]["seed"] = json!(5000);
    execute(&mut session, "paint.stabilized_stroke", next).unwrap();
    assert_eq!(session.stabilized_paint.generated.len(), 4096);
    assert!(!session.stabilized_paint.generated.contains(&first));
    assert!(session.stabilized_paint.generated.front() == Some(&second));
    let mut replacement = params;
    replacement["request_id"] = json!("evicted-replacement");
    replacement["expected_revision"] = json!(4);
    replacement["replace_index"] = json!(0);
    replacement["replace_stroke_sha256"] = json!(original_digest);
    assert!(
        execute(&mut session, "paint.stabilized_stroke", replacement)
            .unwrap_err()
            .contains("provenance")
    );
    assert_eq!(session.revision, 4);
    let params = open_params(&session, &saved, "replace-project");
    execute(&mut session, "project.open", params).unwrap();
    assert!(session.stabilized_paint.generated.is_empty());
    assert_eq!(session.history.counts(), (0, 0));
    assert_eq!(session.revision, 5);
}

#[test]
fn pending_identity_cannot_be_reused_by_ordinary_command_or_another_session() {
    let (mut session, params) = fixture();
    let mut hold = session.acceptance_stabilized_gate.arm();
    let receiver = submit(&mut session, "paint.stabilized_stroke", params.clone());
    hold.wait_entered(Duration::from_secs(3)).unwrap();
    let root = std::env::current_dir().unwrap();
    let error = session
        .command(
            "project.get",
            json!({"session_id":session.session_id,"request_id":"a-original"}),
            &root,
        )
        .unwrap_err();
    assert!(error.contains("different command"));
    let (preset_reply, preset_result) = mpsc::channel();
    session.defer_preset(
        Request {
            prepared_identity: None,
            method: "paint.preset.list".into(),
            params: json!({"session_id":session.session_id,"request_id":"a-original"}),
            reply: preset_reply.into(),
            expires_at: Instant::now() + Duration::from_secs(5),
        },
        root.clone(),
        false,
    );
    assert!(
        preset_result
            .recv_timeout(Duration::from_secs(1))
            .unwrap()
            .unwrap_err()
            .contains("different command")
    );
    let (observation_reply, observation_result) = mpsc::channel();
    session.defer_observation(Request {
        prepared_identity: None,
        method: "asset.diagnostics".into(),
        params: json!({"session_id":session.session_id,"request_id":"a-original"}),
        reply: observation_reply.into(),
        expires_at: Instant::now() + Duration::from_secs(5),
    });
    assert!(
        observation_result
            .recv_timeout(Duration::from_secs(1))
            .unwrap()
            .unwrap_err()
            .contains("different command")
    );
    let (other, _) = fixture();
    let mut foreign = params;
    foreign["session_id"] = json!(other.session_id);
    assert!(
        submit(&mut session, "paint.stabilized_stroke", foreign)
            .recv_timeout(Duration::from_secs(1))
            .unwrap()
            .unwrap_err()
            .contains("Session identity changed")
    );
    hold.release();
    finish(&mut session, &receiver).unwrap();
    assert_eq!(session.revision, 1);
    assert_eq!(session.history.counts(), (1, 0));
}

#[test]
fn archive_rpc_expiry_cancels_optional_identity_but_explicit_identity_recovers() {
    for recoverable in [false, true] {
        let (source, _) = fixture();
        let path = archive(&source.document, "rpc-expiry");
        let mut session = EditorSession::new(Document::default());
        let mut params = open_params(&session, &path, "recoverable-open");
        if !recoverable {
            params.as_object_mut().unwrap().remove("session_id");
            params.as_object_mut().unwrap().remove("request_id");
        }
        let before = session.document.clone();
        let mut hold = session.acceptance_stabilized_gate.arm();
        let receiver = submit(&mut session, "project.load", params.clone());
        hold.wait_entered(Duration::from_secs(3)).unwrap();
        let pending = session.stabilized_paint.pending.as_mut().unwrap();
        let fixed_deadline = pending.deadline;
        pending.api.as_mut().unwrap().expire_all_waiters_for_test();
        session.poll_stabilized_paint();
        assert!(
            receiver
                .recv_timeout(Duration::from_secs(1))
                .unwrap()
                .unwrap_err()
                .contains("RPC deadline")
        );
        let pending = session.stabilized_paint.pending.as_ref().unwrap();
        assert_eq!(pending.api.as_ref().unwrap().waiter_count_for_test(), 0);
        assert_eq!(pending.deadline, fixed_deadline);
        assert_eq!(pending.status.cancel_requested, !recoverable);
        assert_eq!(session.document, before);
        assert_eq!(session.revision, 0);
        if recoverable {
            let retry = submit(&mut session, "project.load", params);
            assert_eq!(
                session.stabilized_paint.pending.as_ref().unwrap().deadline,
                fixed_deadline
            );
            hold.release();
            let result = finish(&mut session, &retry).unwrap();
            assert_eq!(session.document, source.document);
            assert_eq!(session.revision, 1);
            let terminal = status(&mut session, "recoverable-open");
            assert_eq!(terminal["state"], "complete");
            assert_eq!(terminal["result"], result);
        } else {
            hold.release();
            retire(&mut session);
            assert_eq!(session.document, before);
            assert_eq!(session.revision, 0);
            assert_eq!(session.history.counts(), (0, 0));
            assert!(session.lease.is_none());
            assert!(asset::archive::ProjectLease::acquire_for_load(&path).is_ok());
        }
    }
}

#[test]
fn committed_retirement_cannot_be_relabelled_by_cancel_or_deadline() {
    let (mut session, params) = fixture();
    let budget = session.stabilization_scratch_budget();
    let mut hold = session.acceptance_stabilized_retirement_gate.arm();
    let receiver = submit_shared(&mut session, params);
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        session.poll_stabilized_paint();
        if session
            .stabilized_paint
            .pending
            .as_ref()
            .is_some_and(|pending| pending.status.committed_revision == Some(1))
        {
            break;
        }
        assert!(Instant::now() < deadline, "publication timed out");
        thread::yield_now();
    }
    hold.wait_entered(Duration::from_secs(3)).unwrap();
    assert!(budget.retained_bytes() > 0);
    let observed = session
        .preparation_command(
            "paint.preparation.cancel",
            &json!({"target_request_id":"a-original","expected_revision":1}),
        )
        .unwrap();
    assert_eq!(observed["state"], "retiring");
    assert_eq!(observed["committed_revision"], 1);
    assert_eq!(observed["cancel_requested"], false);
    assert_eq!(observed["receipt_available"], false);
    session.stabilized_paint.pending.as_mut().unwrap().deadline = Instant::now();
    session.poll_stabilized_paint();
    assert_eq!(status(&mut session, "a-original")["state"], "retiring");
    assert_eq!(session.revision, 1);
    assert_eq!(session.history.counts(), (1, 0));
    assert!(budget.retained_bytes() > 0);
    let working_and_reply_bytes = budget.retained_bytes();
    hold.release();
    retire(&mut session);
    assert_eq!(status(&mut session, "a-original")["state"], "complete");
    let reply_bytes = session.receipts["a-original"].1.retained_bytes();
    assert!(reply_bytes > 0);
    assert!(working_and_reply_bytes > reply_bytes);
    wait_for_retained_bytes(&budget, reply_bytes);
    // The exact remaining charge belongs to the shared reply. Worker/source/history
    // preparation storage has retired while the transport still owns its queued reply.
    assert_eq!(budget.retained_bytes(), reply_bytes);
    session.receipts.clear();
    assert_eq!(budget.retained_bytes(), reply_bytes);
    let reply = receiver.recv_timeout(Duration::from_secs(1)).unwrap();
    assert_eq!(reply.retained_bytes(), reply_bytes);
    assert_eq!(reply.success_fields().unwrap()["revision"], 1);
    assert_eq!(budget.retained_bytes(), reply_bytes);
    drop(reply);
    wait_for_retained_bytes(&budget, 0);
    assert_eq!(budget.retained_bytes(), 0);
}

#[test]
fn worker_panic_and_disconnect_retire_then_allow_fresh_request() {
    for disconnect in [false, true] {
        let (mut session, mut params) = fixture();
        let before = session.document.clone();
        let budget = session.stabilization_scratch_budget();
        session.acceptance_stabilized_panic = !disconnect;
        session.acceptance_stabilized_disconnect = disconnect;
        let receiver = submit_shared(&mut session, params.clone());
        retire(&mut session);
        let error = session.receipts["a-original"].1.error().unwrap().to_owned();
        assert!(error.contains(if disconnect {
            "disconnected"
        } else {
            "panicked"
        }));
        let terminal = status(&mut session, "a-original");
        assert_eq!(terminal["state"], "error");
        assert_eq!(terminal["error"], error);
        assert_eq!(terminal["receipt_available"], true);
        assert_eq!(session.document, before);
        assert_eq!(session.history.counts(), (0, 0));
        assert_eq!(session.revision, 0);
        assert!(session.stabilized_paint.pending.is_none());
        let reply_bytes = session.receipts["a-original"].1.retained_bytes();
        assert!(reply_bytes > 0);
        wait_for_retained_bytes(&budget, reply_bytes);
        assert_eq!(budget.retained_bytes(), reply_bytes);
        session.receipts.clear();
        assert_eq!(budget.retained_bytes(), reply_bytes);
        let reply = receiver.recv_timeout(Duration::from_secs(1)).unwrap();
        assert_eq!(reply.retained_bytes(), reply_bytes);
        assert_eq!(reply.error(), Some(error.as_str()));
        assert_eq!(budget.retained_bytes(), reply_bytes);
        drop(reply);
        wait_for_retained_bytes(&budget, 0);
        assert_eq!(budget.retained_bytes(), 0);
        session.acceptance_stabilized_panic = false;
        session.acceptance_stabilized_disconnect = false;
        params["request_id"] = json!("after-worker-fault");
        execute(&mut session, "paint.stabilized_stroke", params).unwrap();
        assert_eq!(session.revision, 1);
        assert_eq!(session.history.counts(), (1, 0));
    }
}

#[test]
fn controller_unwind_releases_gate_before_session_close_drains_worker() {
    let (mut session, params) = fixture();
    let source = Arc::downgrade(session.document.asset.as_ref().unwrap());
    let budget = session.stabilization_scratch_budget();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
        // Reverse local-drop order releases the hold before session drains its worker.
        let hold = session.acceptance_stabilized_gate.arm();
        let _receiver = submit(&mut session, "paint.stabilized_stroke", params);
        hold.wait_entered(Duration::from_secs(3)).unwrap();
        assert_eq!(session.revision, 0);
        panic!("intentional fixture controller unwind");
    }));
    assert!(result.is_err());
    assert!(
        source.upgrade().is_none(),
        "session close must drain captured source ownership before returning"
    );
    wait_for_retained_bytes(&budget, 0);
    assert_eq!(budget.retained_bytes(), 0);
}
