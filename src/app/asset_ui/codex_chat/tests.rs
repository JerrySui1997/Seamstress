use super::*;
use crate::asset::{MaterialLayer, Selection, mesh};
use serde_json::json;

const THREAD: &str = "5323d11c-e051-4ab5-8c43-1fae6c935210";

#[test]
fn accepts_only_a_local_codex_chat_link() {
    let link = format!("  codex://threads/{}  ", THREAD.to_uppercase());
    assert_eq!(parse_link(&link).as_deref(), Some(THREAD));
    for invalid in [
        THREAD.to_string(),
        format!("https://chatgpt.com/c/{THREAD}"),
        format!("codex://threads/{THREAD}?other=true"),
        format!("codex://threads/{THREAD}/more"),
        "codex://threads/--last".to_string(),
    ] {
        assert!(parse_link(&invalid).is_none(), "{invalid}");
    }
}

fn project() -> AssetProject {
    let mesh = mesh::from_obj(
        b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
        "PRIVATE_MESH_NAME",
    )
    .unwrap();
    let mut project = AssetProject::new(mesh, [64, 64]).unwrap();
    for id in [11, 12] {
        let mut layer = MaterialLayer::new(id, "Fabric", MaterialOperation::Fill);
        layer.mask.selection = Some(21);
        layer.mask.image = Some("PRIVATE_RESOURCE".into());
        layer
            .channels
            .insert(Channel::Roughness, [0.75, 0.0, 0.0, 1.0]);
        project.texture_sets[0].layers.push(layer);
    }
    project.selections = [21, 22]
        .map(|id| Selection {
            id,
            name: "Sleeve".into(),
            mesh_hash: project.mesh.sha256.clone(),
            triangles: vec![0],
        })
        .to_vec();
    project
}

#[test]
fn sent_context_keeps_exact_targets_when_selection_moves() {
    let project = project();
    let set = &project.texture_sets[0];
    let mut chat = Chat::default();
    chat.focus(4, 22);
    let first = chat
        .context(&project, set, Some(11), 4, 7)
        .prompt("Try more roughness?");
    chat.focus(4, 21);
    let second = chat
        .context(&project, set, Some(12), 4, 8)
        .prompt("Try less roughness?");
    let context: Value = serde_json::from_str(first.lines().nth(1).unwrap()).unwrap();
    let updated: Value = serde_json::from_str(second.lines().nth(1).unwrap()).unwrap();
    assert_eq!(context["layer"]["id"], 11);
    assert_eq!(context["polygroup"]["id"], 22);
    assert_eq!(updated["layer"]["id"], 12);
    assert_eq!(updated["polygroup"]["id"], 21);
    assert!(first.contains("\"revision\":7") && first.contains("0.75"));
    assert!(first.contains("\"source\":\"focused\""));
    for private in [
        "PRIVATE_MESH_NAME",
        "PRIVATE_RESOURCE",
        "triangles",
        &project.mesh.sha256,
    ] {
        assert!(!first.contains(private));
    }
}

#[test]
fn deleted_focus_falls_back_to_mask_and_document_switch_clears_focus() {
    let mut project = project();
    let mut chat = Chat::default();
    chat.focus(4, 22);
    let replacement = chat.context(&project, &project.texture_sets[0], Some(11), 5, 7);
    assert_eq!(replacement.polygroup.map(|(group, _)| group.id), Some(21));

    project.selections.retain(|group| group.id == 22);
    assert!(
        chat.context(&project, &project.texture_sets[0], Some(11), 5, 8)
            .polygroup
            .is_none()
    );
    chat.focus(5, 22);
    project.selections.clear();
    assert!(
        chat.context(&project, &project.texture_sets[0], Some(11), 5, 9)
            .polygroup
            .is_none()
    );
}

#[test]
fn saved_history_deduplicates_ids_and_ignores_nonchat_items() {
    let item = |id: &str, content: &str| {
        json!({
            "turnId": "turn",
            "item": {"id": id, "type":"agentMessage", "text": content}
        })
    };
    let mut history = transport::History::default();
    history.push(&item("b", "latest"));
    history.push(&item("b", "duplicate"));
    history.push(&json!({"turnId":"turn","item":{"id":"cmd","type":"commandExecution"}}));
    history.push(&item("a", "earliest"));
    let messages = history.finish();
    assert_eq!(
        messages
            .iter()
            .map(|message| message.text.as_str())
            .collect::<Vec<_>>(),
        ["earliest", "latest"]
    );
}

#[test]
fn queue_resume_warning_does_not_treat_a_queued_message_as_unsent() {
    use transport::{Delivery, queue_result};
    assert_eq!(queue_result(true, false), Delivery::Queued);
    assert_eq!(queue_result(true, true), Delivery::NeedsOpen);
    assert_eq!(queue_result(false, false), Delivery::Unconfirmed);
}

#[test]
fn disconnect_ignores_late_history_and_delivery() {
    let mut chat = Chat::default();
    let (tx, rx) = mpsc::channel();
    chat.events = Some(rx);
    chat.disconnect();
    assert!(
        tx.send(transport::Event::Delivered(transport::Delivery::Queued))
            .is_err()
    );
    assert!(
        tx.send(transport::Event::History(Ok(transport::Snapshot {
            title: Some("Old link".into()),
            messages: Vec::new(),
        })))
        .is_err()
    );
    assert!(chat.events.is_none() && chat.title.is_none());
}

#[test]
fn unavailable_codex_keeps_the_link_and_draft_ready_to_retry() {
    let mut chat = Chat {
        thread_id: Some(THREAD.into()),
        link_input: format!("codex://threads/{THREAD}"),
        draft: "Keep this question".into(),
        refreshing: true,
        ..Chat::default()
    };
    let (tx, rx) = mpsc::channel();
    chat.events = Some(rx);
    tx.send(Event::History(Err("Install or update Codex.")))
        .unwrap();
    chat.poll();
    assert!(!chat.verified && !chat.refreshing);
    assert!(chat.thread_id.is_none());
    assert_eq!(parse_link(&chat.link_input).as_deref(), Some(THREAD));
    assert_eq!(chat.draft, "Keep this question");
    assert_eq!(chat.history_error, Some("Install or update Codex."));
}

#[test]
fn question_transcript_preserves_text_and_hides_delivery_instructions() {
    let project = project();
    let question = "Try more roughness?\n\nKeep the fabric soft.";
    let prompt = Chat::default()
        .context(&project, &project.texture_sets[0], Some(11), 4, 7)
        .prompt(question);
    let (targets, displayed) = parse_prompt(&prompt).expect("Seamstress prompt");
    assert_eq!(targets["layer"]["name"], "Fabric");
    assert_eq!(displayed, question);
}

#[test]
fn new_saved_reply_clears_the_open_codex_notice() {
    let assistant = |id: &str| {
        let mut history = transport::History::default();
        history.push(&json!({
            "turnId": "turn", "item": {"id": id, "type": "agentMessage", "text": "Same reply text"}
        }));
        history.finish()
    };
    let (tx, rx) = mpsc::channel();
    let mut chat = Chat {
        events: Some(rx),
        messages: assistant("old"),
        delivery: Some(Delivery::NeedsOpen),
        ..Chat::default()
    };
    tx.send(Event::History(Ok(transport::Snapshot {
        title: None,
        messages: assistant("new"),
    })))
    .unwrap();
    chat.poll();
    assert!(chat.delivery.is_none());
}
