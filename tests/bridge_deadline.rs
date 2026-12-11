use std::{
    io::{BufRead, Write},
    net::TcpListener,
    time::{Duration, Instant},
};
use texture_workshop::bridge::{self, Session};

#[test]
fn client_deadline_bounds_slow_drip_response_not_each_individual_read() {
    let mut random = [0; 8];
    getrandom::fill(&mut random).unwrap();
    let root = std::env::temp_dir().join(format!("tw-deadline-{:x}", u64::from_le_bytes(random)));
    std::fs::create_dir(&root).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let file = root.join("session.json");
    let session = Session {
        api_version: 1,
        address: listener.local_addr().unwrap(),
        token: "a".repeat(64),
        workspace: root.clone(),
        owner_pid: Some(std::process::id()),
    };
    std::fs::write(&file, serde_json::to_vec(&session).unwrap()).unwrap();
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let mut request = String::new();
        std::io::BufReader::new(socket.try_clone().unwrap())
            .read_line(&mut request)
            .unwrap();
        for byte in b"{\"ok\":true,\"result\":{}}\n" {
            if socket.write_all(&[*byte]).is_err() {
                break;
            }
            std::thread::sleep(Duration::from_millis(35));
        }
    });
    let start = Instant::now();
    let error = bridge::call_with_timeout(
        &file,
        "project.get",
        serde_json::json!({}),
        Duration::from_millis(140),
    )
    .unwrap_err();
    assert!(error.contains("deadline"), "{error}");
    assert!(
        start.elapsed() < Duration::from_millis(600),
        "deadline reset between reads"
    );
    server.join().unwrap();
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn zero_deadline_never_dispatches_a_request() {
    let start = Instant::now();
    let error = bridge::call_with_timeout(
        std::path::Path::new("not-a-session.json"),
        "project.get",
        serde_json::json!({}),
        Duration::ZERO,
    )
    .unwrap_err();
    assert!(error.contains("deadline"));
    assert!(start.elapsed() < Duration::from_millis(100));
}
