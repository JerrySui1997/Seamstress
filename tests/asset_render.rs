use std::sync::Arc;
use texture_workshop::{
    asset::{
        AssetProject, Channel,
        evaluator::EvaluatedSet,
        mesh::from_obj,
        render::{Camera, MeshRenderer, ViewMode, ViewSettings},
        runtime::MaterialMaps,
    },
    gpu::{GpuContext, wgpu},
    pixels::Pixels,
    presentation::DisplayImage,
};
fn project() -> Arc<AssetProject> {
    let mesh=from_obj(b"v -1 -1 0\nv 0 -1 0\nv 0 1 0\nv -1 1 0\nv 1 -1 0\nv 1 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\no Left\nusemtl A\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\no Right\nusemtl B\nf 2/1 5/2 6/3\nf 2/1 6/3 3/4\n", "two panels").unwrap();
    Arc::new(AssetProject::new(mesh, [8, 8]).unwrap())
}
fn maps(p: &AssetProject) -> Arc<MaterialMaps> {
    Arc::new(
        p.texture_sets
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let maps = Channel::ALL
                    .into_iter()
                    .map(|c| {
                        let value = match c {
                            Channel::BaseColor => {
                                if i == 0 {
                                    [0.5, 0.1, 0.05, 1.]
                                } else {
                                    [0.05, 0.5, 0.1, 1.]
                                }
                            }
                            Channel::Normal => [0.5, 0.5, 1., 1.],
                            Channel::Roughness => [0.5; 4],
                            Channel::Occlusion | Channel::Opacity => [1.; 4],
                            _ => [0., 0., 0., 1.],
                        };
                        (
                            c,
                            Arc::new(Pixels {
                                width: 8,
                                height: 8,
                                channels: 4,
                                bits: 8,
                                data: value.repeat(64),
                            }),
                        )
                    })
                    .collect();
                (
                    s.id,
                    Arc::new(EvaluatedSet {
                        texture_set_id: s.id,
                        resolution: [8, 8],
                        maps,
                    }),
                )
            })
            .collect(),
    )
}
fn settings(p: &AssetProject) -> ViewSettings {
    let mut s = ViewSettings::framed(&p.mesh);
    s.camera = Camera {
        eye: [0., 0., 4.],
        target: [0., 0., 0.],
        up: [0., 1., 0.],
        vertical_fov_degrees: 45.,
        near: 0.1,
        far: 10.,
    };
    s
}

fn native_pixels(
    renderer: &mut MeshRenderer,
    gpu: &GpuContext,
    view: &ViewSettings,
    prepare: bool,
) -> Vec<u8> {
    let size = [32, 32];
    let output = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("native frame retention regression"),
        size: wgpu::Extent3d {
            width: 32,
            height: 32,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let readback = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 256 * 32,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    if prepare {
        assert!(renderer.prepare_native(size, view, &mut encoder).unwrap());
    }
    let target = output.create_view(&Default::default());
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &target,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        renderer.draw_native(&mut pass);
    }
    encoder.copy_texture_to_buffer(
        output.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &readback,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(256),
                rows_per_image: Some(32),
            },
        },
        output.size(),
    );
    let submission = gpu.queue.submit([encoder.finish()]);
    let (send, receive) = std::sync::mpsc::sync_channel(1);
    readback
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            send.send(result).unwrap();
        });
    gpu.device
        .poll(wgpu::PollType::Wait {
            submission_index: Some(submission),
            timeout: None,
        })
        .unwrap();
    receive.recv().unwrap().unwrap();
    let mapped = readback.slice(..).get_mapped_range();
    mapped
        .chunks_exact(256)
        .flat_map(|row| row[..128].iter().copied())
        .collect()
}

#[test]
fn native_scene_replacement_keeps_last_image_while_preparation_is_deferred() {
    let p = project();
    let gpu = GpuContext::headless().unwrap();
    let mut renderer = MeshRenderer::new(gpu.clone(), wgpu::TextureFormat::Rgba8Unorm).unwrap();
    let mut view = settings(&p);
    view.mode = ViewMode::Unlit;
    renderer.set_scene(p.clone(), maps(&p)).unwrap();
    let before = native_pixels(&mut renderer, &gpu, &view, true);
    let mut replacement = (*maps(&p)).clone();
    let old = &replacement[&p.texture_sets[0].id];
    let mut channels = old.maps.clone();
    channels.insert(
        Channel::BaseColor,
        Arc::new(Pixels {
            width: 8,
            height: 8,
            channels: 4,
            bits: 8,
            data: [0.05, 0.1, 0.8, 1.].repeat(64),
        }),
    );
    replacement.insert(
        p.texture_sets[0].id,
        Arc::new(EvaluatedSet {
            texture_set_id: p.texture_sets[0].id,
            resolution: [8, 8],
            maps: channels,
        }),
    );
    renderer
        .set_scene(p.clone(), Arc::new(replacement))
        .unwrap();
    assert!(
        !renderer.native_is_ready(),
        "replacement is not yet displayed"
    );
    let occupied = gpu.error_scope("deferred replacement test").unwrap();
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    assert!(
        !renderer
            .prepare_native([32, 32], &view, &mut encoder)
            .unwrap()
    );
    drop(occupied);
    let during = native_pixels(&mut renderer, &gpu, &view, false);
    assert!(
        during == before,
        "a deferred layer update must retain the prior image instead of blanking it"
    );
    let after = native_pixels(&mut renderer, &gpu, &view, true);
    assert_ne!(
        after, before,
        "the next prepared frame must show the changed material"
    );
}
fn pixel(i: &DisplayImage, x: usize, y: usize) -> [u8; 4] {
    i.rgba[(y * i.size[0] + x) * 4..][..4].try_into().unwrap()
}
#[test]
fn camera_rays_match_top_left_nonsquare() {
    let p = project();
    let c = settings(&p).camera;
    let (_, center) = c.ray([100., 50.], [200, 100]).unwrap();
    assert!((center[2] + 1.).abs() < 1e-6);
    let (_, corner) = c.ray([0., 0.], [200, 100]).unwrap();
    assert!(corner[0] < 0. && corner[1] > 0.);
    let mut bad = c;
    bad.up = [0., 0., 1.];
    assert!(bad.validate().is_err());
}
#[test]
fn hardware_render_material_ids_depth_uv_and_gamma() {
    let gpu = GpuContext::headless().unwrap();
    let p = project();
    let mut r = MeshRenderer::new(gpu, wgpu::TextureFormat::Rgba8Unorm).unwrap();
    r.set_scene(p.clone(), maps(&p)).unwrap();
    let mut s = settings(&p);
    s.mode = ViewMode::Unlit;
    let i = r.capture([200, 100], &s).unwrap();
    let a = pixel(&i, 80, 50);
    let b = pixel(&i, 120, 50);
    assert!((a[0] as i32 - 128).abs() < 3, "{a:?}");
    assert!(b[1] > 120 && b[0] < 20, "{b:?}");
    s.mode = ViewMode::PartId;
    let ids = r.capture([200, 100], &s).unwrap();
    assert_ne!(pixel(&ids, 80, 50), pixel(&ids, 120, 50));
    s.mode = ViewMode::Depth;
    let d = r.capture([200, 100], &s).unwrap();
    assert!((pixel(&d, 80, 50)[0] as i32 - 100).abs() < 3);
    s.mode = ViewMode::Uv;
    let uv = r.capture([200, 100], &s).unwrap();
    assert!(pixel(&uv, 80, 40)[1] > pixel(&uv, 80, 60)[1]);
    s.mode = ViewMode::Lit;
    let lit = r.capture([200, 100], &s).unwrap();
    assert!(pixel(&lit, 80, 50)[0] > 20);
    if let Ok(dir) = std::env::var("ASSET_RENDER_EVIDENCE") {
        std::fs::create_dir_all(&dir).unwrap();
        for (name, img) in [
            ("unlit", i),
            ("part", ids),
            ("depth", d),
            ("uv", uv),
            ("lit", lit),
        ] {
            image::save_buffer(
                std::path::Path::new(&dir).join(format!("{name}.png")),
                &img.rgba,
                img.size[0] as u32,
                img.size[1] as u32,
                image::ColorType::Rgba8,
            )
            .unwrap();
        }
    }
    assert!(r.capture([4096, 4096], &s).is_err());
    let mut invalid = (*maps(&p)).clone();
    invalid.remove(&p.texture_sets[0].id);
    assert!(r.set_scene(p.clone(), Arc::new(invalid)).is_err());
}
#[test]
fn gpu_transfer_normal_handedness_and_failure_recovery() {
    let gpu = GpuContext::headless().unwrap();
    let p = project();
    let mut s = settings(&p);
    s.mode = ViewMode::Unlit;
    let capture = |format| {
        let mut r = MeshRenderer::new(gpu.clone(), format).unwrap();
        r.set_scene(p.clone(), maps(&p)).unwrap();
        r.capture([101, 73], &s).unwrap()
    };
    let linear = capture(wgpu::TextureFormat::Rgba8Unorm);
    let srgb = capture(wgpu::TextureFormat::Bgra8UnormSrgb);
    for (a, b) in linear.rgba.iter().zip(&srgb.rgba) {
        assert!(
            (*a as i32 - *b as i32).abs() <= 1,
            "target transfer mismatch"
        );
    }
    let mut project = (*p).clone();
    let mesh = Arc::make_mut(&mut project.mesh);
    for v in &mut mesh.vertices {
        v.tangent = [1., 0., 0., -1.];
    }
    let project = Arc::new(project);
    let mut evaluated = (*maps(&project)).clone();
    for set in evaluated.values_mut() {
        let set = Arc::get_mut(set).unwrap();
        set.maps.insert(
            Channel::Normal,
            Arc::new(Pixels {
                width: 8,
                height: 8,
                channels: 4,
                bits: 8,
                data: [0.5, 1., 0.5, 1.].repeat(64),
            }),
        );
    }
    let mut r = MeshRenderer::new(gpu.clone(), wgpu::TextureFormat::Rgba8Unorm).unwrap();
    let evaluated = Arc::new(evaluated);
    r.set_scene(project.clone(), evaluated.clone()).unwrap();
    s.mode = ViewMode::Normal;
    let image = r.capture([200, 100], &s).unwrap();
    let n = pixel(&image, 80, 50);
    assert!(n[1] < 2 && n[0] > 125 && n[2] > 125, "{n:?}");
    // The same surface is visible and normal-flipped from its back.
    s.camera.eye = [0., 0., -4.];
    let back = r.capture([200, 100], &s).unwrap();
    assert!(pixel(&back, 80, 50)[1] > 253);
    // Failed native preparation blocks native paint, then valid settings recover.
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    let mut bad = s.clone();
    bad.camera.near = -1.;
    assert!(r.prepare_native([200, 100], &bad, &mut encoder).is_err());
    assert!(r.last_error.is_some());
    r.prepare_native([200, 100], &s, &mut encoder).unwrap();
    assert!(r.last_error.is_none());
    gpu.queue.submit([encoder.finish()]);
    assert!(
        r.set_scene(project.clone(), Arc::new(MaterialMaps::new()))
            .is_err()
    );
    assert!(r.capture([200, 100], &s).is_ok());
    assert!(r.replacement_error.is_some());
    r.set_scene(project, evaluated).unwrap();
    assert!(r.replacement_error.is_none());
    assert!(r.capture([200, 100], &s).is_ok());
}
#[test]
fn gpu_uv_color_orientation_and_linear_light_mips() {
    let gpu = GpuContext::headless().unwrap();
    let p = project();
    let mut m = (*maps(&p)).clone();
    for set in m.values_mut() {
        let set = Arc::get_mut(set).unwrap();
        let mut data = vec![];
        for y in 0..8 {
            for _x in 0..8 {
                data.extend(if y < 4 {
                    [1., 0., 0., 1.]
                } else {
                    [0., 0., 1., 1.]
                });
            }
        }
        set.maps.insert(
            Channel::BaseColor,
            Arc::new(Pixels {
                width: 8,
                height: 8,
                channels: 4,
                bits: 8,
                data,
            }),
        );
    }
    let mut r = MeshRenderer::new(gpu, wgpu::TextureFormat::Rgba8Unorm).unwrap();
    r.set_scene(p.clone(), Arc::new(m)).unwrap();
    let mut s = settings(&p);
    s.mode = ViewMode::Unlit;
    let image = r.capture([200, 100], &s).unwrap();
    assert!(pixel(&image, 80, 35)[0] > 250);
    assert!(pixel(&image, 80, 65)[2] > 250);
    // A distant black/white checker must converge toward sRGB188, not sRGB128.
    let mut m = (*maps(&p)).clone();
    for set in m.values_mut() {
        let set = Arc::get_mut(set).unwrap();
        let mut data = vec![];
        for y in 0..8 {
            for x in 0..8 {
                let v = ((x + y) % 2) as f32;
                data.extend([v, v, v, 1.]);
            }
        }
        set.maps.insert(
            Channel::BaseColor,
            Arc::new(Pixels {
                width: 8,
                height: 8,
                channels: 4,
                bits: 8,
                data,
            }),
        );
    }
    r.set_scene(p.clone(), Arc::new(m)).unwrap();
    let image = r.capture([12, 8], &s).unwrap();
    let c = pixel(&image, 5, 4);
    assert!((c[0] as i32 - 188).abs() < 4, "linear-light mip {c:?}");
}
#[test]
fn gpu_continuous_transparency_blends_and_inspects_front_surface() {
    let gpu = GpuContext::headless().unwrap();
    let mut p = (*project()).clone();
    let mesh = Arc::make_mut(&mut p.mesh);
    let right_part = mesh.triangles.last().unwrap().part;
    let right: std::collections::HashSet<_> = mesh
        .triangles
        .iter()
        .filter(|t| t.part == right_part)
        .flat_map(|t| t.vertices)
        .collect();
    for index in right {
        let v = &mut mesh.vertices[index as usize];
        v.position[0] -= 1.;
        v.position[2] -= 0.3;
    }
    let p = Arc::new(p);
    let mut m = (*maps(&p)).clone();
    for (index, set) in p.texture_sets.iter().enumerate() {
        let e = Arc::get_mut(m.get_mut(&set.id).unwrap()).unwrap();
        let color = if index == 0 {
            [1., 0., 0., 1.]
        } else {
            [0., 0., 1., 1.]
        };
        e.maps.insert(
            Channel::BaseColor,
            Arc::new(Pixels {
                width: 8,
                height: 8,
                channels: 4,
                bits: 8,
                data: color.repeat(64),
            }),
        );
        let alpha = if index == 0 { 0.25 } else { 1. };
        e.maps.insert(
            Channel::Opacity,
            Arc::new(Pixels {
                width: 8,
                height: 8,
                channels: 4,
                bits: 8,
                data: [alpha, alpha, alpha, 1.].repeat(64),
            }),
        );
    }
    let mut r = MeshRenderer::new(gpu, wgpu::TextureFormat::Rgba8Unorm).unwrap();
    r.set_scene(p.clone(), Arc::new(m)).unwrap();
    let mut s = settings(&p);
    s.mode = ViewMode::Unlit;
    let image = r.capture([200, 100], &s).unwrap();
    let c = pixel(&image, 80, 50);
    assert!(
        (c[0] as i32 - 137).abs() < 3 && (c[2] as i32 - 225).abs() < 3 && c[3] == 255,
        "continuous linear-light alpha: {c:?}"
    );
    s.mode = ViewMode::PartId;
    let ids = r.capture([200, 100], &s).unwrap();
    assert_eq!(pixel(&ids, 80, 50), [1, 0, 0, 255]);
    s.mode = ViewMode::Depth;
    let depth = r.capture([200, 100], &s).unwrap();
    assert!((pixel(&depth, 80, 50)[0] as i32 - 100).abs() < 3);
}
#[test]
fn hardware_reference_fixture_capture() {
    let Ok(path) = std::env::var("ASSET_RENDER_FIXTURE") else {
        return;
    };
    let directory = std::env::var("ASSET_RENDER_EVIDENCE").unwrap();
    std::fs::create_dir_all(&directory).unwrap();
    let mesh = from_obj(&std::fs::read(path).unwrap(), "reference washer").unwrap();
    let p = Arc::new(AssetProject::new(mesh, [8, 8]).unwrap());
    let mut evaluated = (*maps(&p)).clone();
    for (index, set) in p.texture_sets.iter().enumerate() {
        let e = Arc::get_mut(evaluated.get_mut(&set.id).unwrap()).unwrap();
        for channel in [
            Channel::BaseColor,
            Channel::Metallic,
            Channel::Roughness,
            Channel::Opacity,
        ] {
            let value = match (channel, index) {
                (Channel::BaseColor, 0) => [0.72, 0.78, 0.83, 1.],
                (Channel::BaseColor, _) => [0.08, 0.14, 0.18, 1.],
                (Channel::Metallic, 0) => [0.55; 4],
                (Channel::Roughness, 0) => [0.28; 4],
                (Channel::Roughness, _) => [0.13; 4],
                (Channel::Opacity, 0) => [1.; 4],
                (Channel::Opacity, _) => [0.35, 0.35, 0.35, 1.],
                _ => [0.; 4],
            };
            e.maps.insert(
                channel,
                Arc::new(Pixels {
                    width: 8,
                    height: 8,
                    channels: 4,
                    bits: 8,
                    data: value.repeat(64),
                }),
            );
        }
    }
    let gpu = GpuContext::headless().unwrap();
    std::fs::write(
        std::path::Path::new(&directory).join("adapter.txt"),
        format!("{:?}", gpu.adapter_info),
    )
    .unwrap();
    let mut r = MeshRenderer::new(gpu, wgpu::TextureFormat::Bgra8Unorm).unwrap();
    r.set_scene(p.clone(), Arc::new(evaluated)).unwrap();
    let mut s = ViewSettings::framed(&p.mesh);
    for (name, mode) in [
        ("washer-lit", ViewMode::Lit),
        ("washer-unlit", ViewMode::Unlit),
        ("washer-ids", ViewMode::PartId),
        ("washer-uv", ViewMode::Uv),
        ("washer-depth", ViewMode::Depth),
    ] {
        s.mode = mode;
        let image = r.capture([640, 640], &s).unwrap();
        assert!(image.rgba.chunks_exact(4).any(|v| v[3] > 0));
        image::save_buffer(
            std::path::Path::new(&directory).join(format!("{name}.png")),
            &image.rgba,
            640,
            640,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
}
#[test]
fn picking_matches_pixel_center_and_clipping() {
    let gpu = GpuContext::headless().unwrap();
    let p = project();
    let mut r = MeshRenderer::new(gpu, wgpu::TextureFormat::Rgba8Unorm).unwrap();
    r.set_scene(p.clone(), maps(&p)).unwrap();
    let mut s = settings(&p);
    let hit = r.pick([80.5, 40.5], [200, 100], &s).unwrap().unwrap();
    s.mode = ViewMode::Uv;
    let image = r.capture([200, 100], &s).unwrap();
    let uv = pixel(&image, 80, 40);
    assert!((uv[0] as f32 / 255. - hit.uv[0]).abs() < 0.01);
    assert!((uv[1] as f32 / 255. - hit.uv[1]).abs() < 0.01);
    s.camera.far = 3.;
    assert!(r.pick([80.5, 40.5], [200, 100], &s).unwrap().is_none());
}
#[test]
fn hardware_native_composite_matches_capture_and_callback_builds() {
    let gpu = GpuContext::headless().unwrap();
    let p = project();
    let mut renderer = MeshRenderer::new(gpu.clone(), wgpu::TextureFormat::Rgba8Unorm).unwrap();
    renderer.set_scene(p.clone(), maps(&p)).unwrap();
    let mut s = settings(&p);
    s.mode = ViewMode::Unlit;
    let capture = renderer.capture([200, 100], &s).unwrap();
    let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("native composite regression"),
        size: wgpu::Extent3d {
            width: 200,
            height: 100,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = target.create_view(&Default::default());
    let readback = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 1024 * 100,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    renderer
        .prepare_native([200, 100], &s, &mut encoder)
        .unwrap();
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("egui-compatible pass with no depth"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        renderer.draw_native(&mut pass);
    }
    encoder.copy_texture_to_buffer(
        target.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &readback,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(1024),
                rows_per_image: Some(100),
            },
        },
        target.size(),
    );
    let submission = gpu.queue.submit([encoder.finish()]);
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    readback.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    gpu.device
        .poll(wgpu::PollType::Wait {
            submission_index: Some(submission),
            timeout: Some(std::time::Duration::from_secs(30)),
        })
        .unwrap();
    rx.recv_timeout(std::time::Duration::from_secs(1))
        .unwrap()
        .unwrap();
    let data = readback.slice(..).get_mapped_range();
    let expected = pixel(&capture, 80, 50);
    for c in 0..4 {
        assert!((data[50 * 1024 + 80 * 4 + c] as i32 - expected[c] as i32).abs() <= 1);
    }
    drop(data);
    readback.unmap();
    let renderer = Arc::new(std::sync::Mutex::new(renderer));
    let ctx = eframe::egui::Context::default();
    let _output = ctx.run(Default::default(), |ctx| {
        eframe::egui::CentralPanel::default().show(ctx, |ui| {
            texture_workshop::app::asset_view::canvas(
                ui,
                eframe::egui::Rect::from_min_size(
                    eframe::egui::Pos2::ZERO,
                    eframe::egui::vec2(200., 100.),
                ),
                renderer.clone(),
                s.clone(),
            )
            .unwrap();
        });
    });
}

#[test]
fn native_frame_defers_before_worker_releases_scope_and_recovers() {
    let gpu = GpuContext::headless().unwrap();
    let p = project();
    let s = settings(&p);
    let mut r = MeshRenderer::new(gpu.clone(), wgpu::TextureFormat::Rgba8Unorm).unwrap();
    r.set_scene(p.clone(), maps(&p)).unwrap();
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    assert!(r.prepare_native([200, 100], &s, &mut encoder).unwrap());
    gpu.queue.submit([encoder.finish()]);
    let scope = gpu.error_scope("held worker fixture").unwrap();
    let child_gpu = gpu.clone();
    let child_settings = s.clone();
    let (send, recv) = std::sync::mpsc::channel();
    let child = std::thread::spawn(move || {
        let mut encoder = child_gpu.device.create_command_encoder(&Default::default());
        let result = r.prepare_native([200, 100], &child_settings, &mut encoder);
        assert!(send.send((r, result)).is_ok());
    });
    let result = recv.recv_timeout(std::time::Duration::from_secs(5));
    scope.finish().unwrap();
    child.join().unwrap();
    let (mut r, result) =
        result.expect("native preparation must return before held scope releases");
    assert!(!result.unwrap());
    assert!(r.native_busy);
    assert!(!r.native_is_ready());
    assert!(r.last_error.is_none());
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    // Last accepted native image remains compositable while the next frame defers.
    let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: 200,
            height: 100,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let view = target.create_view(&Default::default());
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        r.draw_native(&mut pass);
    }
    assert!(r.prepare_native([200, 100], &s, &mut encoder).unwrap());
    assert!(!r.native_busy);
    gpu.queue.submit([encoder.finish()]);
    assert!(r.capture([200, 100], &s).is_ok());
}
