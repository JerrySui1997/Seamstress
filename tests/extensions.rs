use std::{path::PathBuf, time::Duration};
use texture_workshop::{extensions, pixels::Pixels};
fn folder() -> PathBuf {
    let mut bytes = [0u8; 8];
    getrandom::fill(&mut bytes).unwrap();
    let p = std::env::temp_dir().join(format!(
        "texture-plugin-test-{:x}",
        u64::from_le_bytes(bytes)
    ));
    std::fs::create_dir(&p).unwrap();
    p
}
#[test]
fn plugin_discovery_rejects_escape_and_unknown_versions() {
    let root = folder();
    let plugin = root.join("sample");
    std::fs::create_dir(&plugin).unwrap();
    std::fs::write(plugin.join("effect.py"), "pass").unwrap();
    let manifest =
        serde_json::json!({"api_version":1,"id":"sample","name":"Sample","entry":"effect.py"});
    std::fs::write(plugin.join("plugin.json"), manifest.to_string()).unwrap();
    assert_eq!(extensions::discover(&root).unwrap().len(), 1);
    let mut bad = manifest.clone();
    bad["entry"] = "../effect.py".into();
    std::fs::write(root.join("effect.py"), "pass").unwrap();
    std::fs::write(plugin.join("plugin.json"), bad.to_string()).unwrap();
    assert!(extensions::discover(&root).is_err());
    bad = manifest;
    bad["api_version"] = 99.into();
    std::fs::write(plugin.join("plugin.json"), bad.to_string()).unwrap();
    assert!(extensions::discover(&root).is_err());
    std::fs::remove_dir_all(root).unwrap();
}
#[test]
fn real_python_plugin_can_transform_pixels_and_times_out() {
    let python = std::env::var("TEXTURE_WORKSHOP_PYTHON")
        .expect("Set TEXTURE_WORKSHOP_PYTHON to run the real Python extension integration test");
    let root = folder();
    let plugin = root.join("sample");
    std::fs::create_dir(&plugin).unwrap();
    std::fs::write(
        plugin.join("plugin.json"),
        serde_json::json!({"api_version":1,"id":"sample","name":"Sample","entry":"effect.py"})
            .to_string(),
    )
    .unwrap();
    std::fs::write(plugin.join("effect.py"),"import json,sys\nfrom PIL import Image,ImageOps\nr=json.load(open(sys.argv[1]))\nim=Image.open(r['input_path'])\nImageOps.invert(im).save(r['output_path'])\n").unwrap();
    let p = extensions::discover(&root).unwrap().remove(0);
    let input = Pixels::new(16, 16, 3, vec![0.2; 16 * 16 * 3]).unwrap();
    let out = extensions::run(
        python.as_ref(),
        &p,
        &serde_json::json!({}),
        &input,
        Duration::from_secs(5),
    )
    .unwrap();
    assert!(out.data.iter().all(|v| (v - 0.8).abs() < 0.005));
    std::fs::write(&p.entry, "import time\ntime.sleep(10)\n").unwrap();
    let error = extensions::run(
        python.as_ref(),
        &p,
        &serde_json::json!({}),
        &input,
        Duration::from_millis(100),
    )
    .unwrap_err();
    assert!(error.contains("time"));
    std::fs::remove_dir_all(root).unwrap();
}
