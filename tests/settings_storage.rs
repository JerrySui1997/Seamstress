use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};
use texture_workshop::{
    local_logs,
    settings::{self, AppPaths, AppSettings, ThemePreference},
    storage::{self, DirectoryLease, Scratch},
};

static NEXT: AtomicU64 = AtomicU64::new(0);
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "tw-settings-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&p).unwrap();
        Self(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn defaults_partial_fields_and_roundtrip() {
    let temp = Temp::new();
    let file = temp.0.join("settings.json");
    assert_eq!(settings::load(&file).settings, AppSettings::default());
    fs::write(&file, r#"{"theme":"light","layout":{"browser":false}}"#).unwrap();
    let loaded = settings::load(&file);
    assert!(loaded.warning.is_none());
    assert_eq!(loaded.settings.theme, ThemePreference::Light);
    assert!(!loaded.settings.layout.browser);
    assert_eq!(loaded.settings.preview_max_side, 2048);
    settings::save(&file, &loaded.settings).unwrap();
    assert_eq!(settings::load(&file).settings, loaded.settings);
    let paths = AppPaths::for_roots(&temp.0, &temp.0.join("local"));
    paths.ensure().unwrap();
    assert!(paths.cache.is_dir());
    assert!(
        paths
            .settings_file
            .ends_with("TextureWorkshop/settings.json")
    );
}

#[test]
fn invalid_and_future_settings_are_preserved() {
    let temp = Temp::new();
    let file = temp.0.join("settings.json");
    for source in [
        "broken",
        r#"{"schema_version":99}"#,
        r#"{"preview_max_side":1}"#,
    ] {
        fs::write(&file, source).unwrap();
        let loaded = settings::load(&file);
        assert!(loaded.warning.is_some());
        assert_eq!(loaded.settings, AppSettings::default());
        assert_eq!(fs::read_to_string(&file).unwrap(), source);
    }
}

#[test]
fn failed_save_preserves_original_and_validation_rejects_bad_values() {
    let temp = Temp::new();
    let file = temp.0.join("settings.json");
    settings::save(&file, &AppSettings::default()).unwrap();
    let before = fs::read(&file).unwrap();
    let mut invalid = AppSettings::default();
    invalid.ui_scale = Some(f32::NAN);
    assert!(settings::save(&file, &invalid).is_err());
    assert_eq!(fs::read(&file).unwrap(), before);
    invalid = AppSettings::default();
    invalid.cache_dir = Some(PathBuf::from("relative"));
    assert!(invalid.validate().is_err());
    let blocked = temp.0.join("blocked");
    fs::create_dir(&blocked).unwrap();
    fs::write(blocked.join("keep"), "keep").unwrap();
    assert!(settings::save(&blocked, &AppSettings::default()).is_err());
    assert_eq!(fs::read_to_string(blocked.join("keep")).unwrap(), "keep");
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let _guard = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&file)
            .unwrap();
        assert!(settings::save(&file, &AppSettings::default()).is_err());
        assert_eq!(fs::read(&file).unwrap(), before);
    }
}

#[test]
fn recents_and_section_resets_preserve_personal_history() {
    let temp = Temp::new();
    let mut settings = AppSettings::default();
    for i in 0..12 {
        settings.note_project(&temp.0.join(format!("{i}.twp")));
    }
    settings.note_project(&temp.0.join("3.twp"));
    assert_eq!(settings.recent_projects.len(), 10);
    assert!(settings.recent_projects[0].ends_with("3.twp"));
    settings.last_import_dir = Some(temp.0.clone());
    settings.theme = ThemePreference::Light;
    settings.undo_steps = 25;
    settings.reset_section(0);
    assert_eq!(settings.theme, ThemePreference::Dark);
    assert_eq!(settings.undo_steps, 25);
    settings.reset_section(2);
    assert_eq!(settings.undo_steps, 100);
    assert_eq!(settings.recent_projects.len(), 10);
    assert_eq!(settings.last_import_dir, Some(temp.0.clone()));
}

#[test]
fn cleanup_preserves_unknown_live_and_young_and_removes_inactive_scratch() {
    let temp = Temp::new();
    let unknown = temp.0.join("unknown");
    fs::create_dir(&unknown).unwrap();
    fs::write(unknown.join("keep"), "keep").unwrap();
    let live = DirectoryLease::create(&temp.0, "scratch").unwrap();
    fs::write(live.path().join("keep"), "live").unwrap();
    assert!(!storage::is_inactive(live.path()));
    assert!(DirectoryLease::acquire_inactive(live.path()).is_err());
    let stale = DirectoryLease::create(&temp.0, "scratch").unwrap();
    let stale_path = stale.path().to_owned();
    fs::write(stale.path().join("data"), "stale").unwrap();
    drop(stale);
    let recovery = DirectoryLease::create(&temp.0, "recovery").unwrap();
    let recovery_path = recovery.path().to_owned();
    drop(recovery);
    assert_eq!(storage::cleanup(&temp.0, Some(7)).unwrap(), 0);
    assert!(stale_path.exists());
    let marker = stale_path.join(".texture-workshop-owner.json");
    let mut metadata: serde_json::Value =
        serde_json::from_slice(&fs::read(&marker).unwrap()).unwrap();
    metadata["created_seconds"] = 0.into();
    fs::write(&marker, serde_json::to_vec(&metadata).unwrap()).unwrap();
    assert!(storage::cleanup(&temp.0, Some(7)).unwrap() >= 5);
    assert!(!stale_path.exists());
    assert!(unknown.exists());
    assert!(live.path().exists());
    assert!(recovery_path.exists());
    assert!(storage::remove_inactive(&unknown).is_err());
    assert!(storage::usage(&temp.0).unwrap() >= 4);
}

#[test]
fn scratch_deletes_after_releasing_ownership_and_guarded_remove_works() {
    let temp = Temp::new();
    let scratch = Scratch::new(&temp.0).unwrap();
    let path = scratch.path().to_owned();
    assert!(path.exists());
    drop(scratch);
    assert!(!path.exists());
    let lease = DirectoryLease::create(&temp.0, "recovery").unwrap();
    let path = lease.path().to_owned();
    drop(lease);
    let acquired = DirectoryLease::acquire_inactive(&path).unwrap();
    assert!(!storage::is_inactive(&path));
    acquired.remove().unwrap();
    assert!(!path.exists());
}

#[cfg(windows)]
#[test]
fn cleanup_rejects_junction_root_and_linked_descendants() {
    use std::process::Command;
    let temp = Temp::new();
    let external = Temp::new();
    fs::write(external.0.join("keep"), "keep").unwrap();
    let junction = temp.0.join("junction");
    assert!(
        Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&junction)
            .arg(&external.0)
            .output()
            .unwrap()
            .status
            .success()
    );
    assert!(storage::cleanup(&junction, None).is_err());
    let lease = DirectoryLease::create(&temp.0, "scratch").unwrap();
    let path = lease.path().to_owned();
    assert!(
        Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(path.join("linked"))
            .arg(&external.0)
            .output()
            .unwrap()
            .status
            .success()
    );
    drop(lease);
    assert!(storage::remove_inactive(&path).is_err());
    assert_eq!(fs::read_to_string(external.0.join("keep")).unwrap(), "keep");
    fs::remove_dir(path.join("linked")).unwrap();
    fs::remove_dir(&junction).unwrap();
}

#[test]
fn logs_redact_complete_structured_payloads_with_quoted_delimiters() {
    for payload in [
        r#"{"note":"}","raw":"SECRET_PIXEL_PAYLOAD"}"#,
        r#"[{"note":"]","raw":"SECRET_PIXEL_PAYLOAD"}]"#,
        r#"{"note":"escaped \" } \\ quote","raw":[{"bytes":"SECRET_PIXEL_PAYLOAD"}]}"#,
        r#"{'note':'}','raw':'SECRET_PIXEL_PAYLOAD'}"#,
    ] {
        let message = format!("pixel_payload={payload} safe diagnostic");
        assert_eq!(
            local_logs::redact(&message),
            "pixel_payload=[REDACTED] safe diagnostic"
        );
    }
    for malformed in [
        r#"{"note":"}","raw":"SECRET_PIXEL_PAYLOAD""#,
        r#"[{"raw":"SECRET_PIXEL_PAYLOAD"]"#,
    ] {
        assert_eq!(
            local_logs::redact(&format!("pixel_payload={malformed}")),
            "pixel_payload=[REDACTED]"
        );
    }
    let temp = Temp::new();
    local_logs::write(
        &temp.0,
        "INFO",
        r#"pixel_payload={"note":"}","raw":"SECRET_PIXEL_PAYLOAD"}"#,
    )
    .unwrap();
    assert!(
        !fs::read_to_string(temp.0.join("texture-workshop.log"))
            .unwrap()
            .contains("SECRET_PIXEL_PAYLOAD")
    );
}

#[test]
fn logs_redact_secrets_and_pixels_and_rotate_with_a_total_bound() {
    let temp = Temp::new();
    let redacted = local_logs::redact(
        r#"session_token=abc123 token: secret Authorization: Bearer xyz pixels=[1,2,3] pixels_base64=AAAA data: [0.5,0.6] normal message"#,
    );
    for secret in ["abc123", "secret", "xyz", "1,2,3", "AAAA"] {
        assert!(!redacted.contains(secret), "{redacted}");
    }
    assert!(!redacted.contains("0.5,0.6"));
    let token = "a".repeat(64);
    assert!(!local_logs::redact(&format!("raw session {token}")).contains(&token));
    let huge = "x".repeat(90_000);
    for _ in 0..1800 {
        local_logs::write(&temp.0, "INFO", &huge).unwrap();
    }
    let files: Vec<_> = fs::read_dir(&temp.0).unwrap().map(|e| e.unwrap()).collect();
    assert_eq!(files.len(), 5);
    let total: u64 = files.iter().map(|e| e.metadata().unwrap().len()).sum();
    assert!(total <= 5 * 5 * 1024 * 1024);
    local_logs::write(&temp.0, "INFO", "session_token=supersecret").unwrap();
    assert!(
        !fs::read_to_string(temp.0.join("texture-workshop.log"))
            .unwrap()
            .contains("supersecret")
    );
}
