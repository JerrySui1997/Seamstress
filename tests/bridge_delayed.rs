use std::io::{BufRead, Write};
use texture_workshop::bridge::Bridge;
#[test]
fn accepted_socket_waits_for_a_delayed_request() {
    let mut b = [0; 8];
    getrandom::fill(&mut b).unwrap();
    let root = std::env::temp_dir().join(format!("texture-delayed-{:x}", u64::from_le_bytes(b)));
    std::fs::create_dir(&root).unwrap();
    let bridge = Bridge::start(&root, &root.join("session.json")).unwrap();
    let session = bridge.session.clone();
    let caller = std::thread::spawn(move || {
        let mut stream = std::net::TcpStream::connect(session.address).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(80));
        let mut request =
            serde_json::json!({"token":session.token,"method":"project.get","params":{}})
                .to_string();
        request.push('\n');
        stream.write_all(request.as_bytes()).unwrap();
        let mut response = String::new();
        std::io::BufReader::new(stream)
            .read_line(&mut response)
            .unwrap();
        serde_json::from_str::<serde_json::Value>(&response).unwrap()
    });
    let request = bridge
        .requests
        .recv_timeout(std::time::Duration::from_secs(2))
        .unwrap();
    request
        .reply
        .send(Ok(serde_json::json!({"revision":1})))
        .unwrap();
    assert_eq!(caller.join().unwrap()["ok"], true);
    drop(request);
    drop(bridge);
    std::fs::remove_dir_all(root).unwrap();
}
