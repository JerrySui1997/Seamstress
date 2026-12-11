use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use texture_workshop::{
    asset::{AssetProject, Channel, MaterialLayer, MaterialOperation, mesh, runtime::AssetWorker},
    gpu::GpuContext,
};

#[test]
fn material_worker_accepts_only_latest_revision() {
    let mesh = mesh::from_obj(
        b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
        "triangle",
    )
    .unwrap();
    let mut project = AssetProject::new(mesh, [16, 16]).unwrap();
    let mut layer = MaterialLayer::new(2, "Color", MaterialOperation::Fill);
    layer.channels.insert(Channel::BaseColor, [1., 0., 0., 1.]);
    project.texture_sets[0].layers.push(layer);
    let worker = AssetWorker::new(GpuContext::headless().unwrap());
    worker.submit(Arc::new(project.clone()), 1, 64);
    project.texture_sets[0].layers[0]
        .channels
        .insert(Channel::BaseColor, [0., 0., 1., 1.]);
    let generation = worker.submit(Arc::new(project.clone()), 2, 64);
    let deadline = Instant::now() + Duration::from_secs(30);
    let accepted = loop {
        if let Some(result) = worker.poll() {
            assert_eq!(result.generation, generation);
            assert_eq!(result.revision, 2);
            let maps = result.result.unwrap();
            let color = &maps[&1].maps[&Channel::BaseColor];
            assert!(color.pixel(8, 8)[2] > 0.99);
            assert!(color.pixel(8, 8)[0] < 0.01);
            break maps;
        }
        assert!(Instant::now() < deadline, "worker timed out");
        std::thread::sleep(Duration::from_millis(5));
    };
    project.texture_sets[0].layers[0].name = "Renamed color".into();
    worker.submit(Arc::new(project), 3, 64);
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(result) = worker.poll() {
            assert_eq!(result.revision, 3);
            assert_eq!(result.stats.tile_submissions, 0);
            assert_eq!(result.stats.reused_sets, 1);
            assert!(Arc::ptr_eq(&accepted[&1], &result.result.unwrap()[&1]));
            break;
        }
        assert!(Instant::now() < deadline, "metadata worker timed out");
        std::thread::sleep(Duration::from_millis(5));
    }
}
