use texture_workshop::{
    document::{Document, Operation},
    session::EditorSession,
};

#[test]
fn session_edits_are_atomic_revision_guarded_and_undoable() {
    let mut session = EditorSession::new(Document::default());
    session
        .edit(0, |document| {
            document.add("Smoothing", Operation::PeriodicSmooth)?;
            Ok(())
        })
        .unwrap();
    assert_eq!(session.revision, 1);
    assert_eq!(session.document.layers.len(), 1);
    let before = session.document.clone();
    assert!(
        session
            .edit(0, |document| {
                document.layers.clear();
                Ok(())
            })
            .is_err()
    );
    assert_eq!(session.document, before);
    assert!(
        session
            .edit(1, |document| {
                document.layers.clear();
                Err::<(), String>("Rejected candidate".into())
            })
            .is_err()
    );
    assert_eq!(session.document, before);
    session.undo(1).unwrap();
    assert_eq!(session.revision, 2);
    assert!(session.document.layers.is_empty());
    session.redo(2).unwrap();
    assert_eq!(session.document, before);
}

#[test]
fn unchanged_session_edit_has_no_history_or_revision() {
    let mut session = EditorSession::new(Document::default());
    session.edit(0, |_| Ok(())).unwrap();
    assert_eq!(session.revision, 0);
    assert_eq!(session.history.counts(), (0, 0));
}

#[test]
fn read_only_session_rejects_direct_history_edits() {
    let mut session = EditorSession::new(Document::default());
    session
        .edit(0, |document| {
            document.add("Smooth", Operation::PeriodicSmooth)
        })
        .unwrap();
    session.read_only = true;
    assert!(session.undo(1).is_err());
    assert!(session.redo(1).is_err());
    assert_eq!(session.revision, 1);
    assert_eq!(session.document.layers.len(), 1);
}
