use texture_workshop::jobs::Jobs;
#[test]
fn background_export_reports_snapshot_revision_and_failures() {
    let mut jobs = Jobs::default();
    let id = jobs
        .submit(7, "normal.png".into(), || {
            std::thread::sleep(std::time::Duration::from_millis(30));
            Err("Invalid map dimensions".into())
        })
        .unwrap();
    assert!(jobs.submit(8, "other.png".into(), || Ok(())).is_err());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while jobs.status(id).unwrap().state == "running" {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let result = jobs.status(id).unwrap();
    assert_eq!(result.state, "error");
    assert_eq!(result.source_revision, 7);
    assert!(result.error.unwrap().contains("dimensions"));
}

#[test]
fn normal_shutdown_waits_for_accepted_export() {
    let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let observed = done.clone();
    let mut jobs = texture_workshop::jobs::Jobs::default();
    jobs.submit(1, "result.png".into(), move || {
        std::thread::sleep(std::time::Duration::from_millis(20));
        done.store(true, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    })
    .unwrap();
    drop(jobs);
    assert!(observed.load(std::sync::atomic::Ordering::SeqCst));
}

#[test]
fn cancellable_job_reports_cancelled_without_publishing_success() {
    let mut jobs = Jobs::default();
    let id = jobs
        .submit_controlled(9, "material".into(), |control| {
            while !control.cancelled() {
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            Err("Export cancelled before publication".into())
        })
        .unwrap();
    jobs.cancel(id).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while jobs.status(id).unwrap().state == "running" {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(jobs.status(id).unwrap().state, "cancelled");
    assert!(jobs.cancel(id).is_err());
}
