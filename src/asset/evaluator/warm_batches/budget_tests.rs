//! CPU admission checks: no adapter, queue, buffer or texture is created here.
use super::*;

fn device_limits(alignment: u32, max_buffer_size: u64) -> wgpu::Limits {
    wgpu::Limits {
        min_uniform_buffer_offset_alignment: alignment,
        max_uniform_buffer_binding_size: 48,
        max_buffer_size,
        ..wgpu::Limits::default()
    }
}

fn normal_limits() -> Limits {
    Limits::new(&device_limits(256, 65_536)).unwrap()
}

fn params(tile: [u32; 4]) -> Params {
    Params {
        size: [8192, 8192, 0, 1],
        tile,
        info: [0, 1, 0, 1],
    }
}

fn queued(batch: &mut Batch<'_>, tile: [u32; 4], work: u64) {
    assert!(matches!(
        batch.push(params(tile), &[], work, &|| false).unwrap(),
        Push::Queued
    ));
}

#[test]
fn parameter_arena_respects_alignment_and_64_kib_descriptor_bound() {
    assert_eq!(std::mem::size_of::<Params>(), 48);
    // Literal expectations include padding, the exact 64 KiB boundary and
    // reduced capacities. A 48-byte binding limit permits a larger arena.
    for (alignment, max_buffer, stride, tiles, bytes) in [
        (1, 65_536, 48, 8, 384),
        (16, 65_536, 48, 8, 384),
        (32, 65_536, 64, 8, 512),
        (256, 65_536, 256, 8, 2048),
        (256, 511, 256, 1, 256),
        (256, 512, 256, 2, 512),
        (8192, 65_536, 8192, 8, 65_536),
        (16_384, 65_536, 16_384, 4, 65_536),
        (32_768, 65_536, 32_768, 2, 65_536),
        (65_536, 65_536, 65_536, 1, 65_536),
        (65_536, u64::MAX, 65_536, 1, 65_536),
    ] {
        let actual = Limits::new(&device_limits(alignment, max_buffer)).unwrap();
        assert_eq!(actual.stride, stride, "alignment {alignment}");
        assert_eq!(actual.tiles, tiles, "alignment {alignment}");
        assert_eq!(actual.bytes(), bytes, "alignment {alignment}");
    }
}

#[test]
fn unusable_or_extreme_device_limits_select_scalar_fallback() {
    for (alignment, max_buffer) in [
        (1, 0),
        (1, 47),
        (256, 255),
        (131_072, u64::MAX),
        (u32::MAX, u64::MAX),
    ] {
        assert!(Limits::new(&device_limits(alignment, max_buffer)).is_none());
    }
    let mut limits = device_limits(256, 65_536);
    limits.max_uniform_buffer_binding_size = 47;
    assert!(Limits::new(&limits).is_none());
}

#[test]
fn ninth_tile_flushes_without_consuming_its_parameter_snapshot() {
    let mut cache = layer_tiles::LayerTileCache::default();
    let mut batch = Batch::new(cache.warm_lease(), normal_limits());
    for x in [0, 256, 512, 768, 1024, 1280, 1536, 1792] {
        let mut value = params([x, 7, 256, 3]);
        value.size[2] = 6;
        value.info = [3, 2, 19, 4];
        assert!(matches!(
            batch.push(value, &[], 1, &|| false).unwrap(),
            Push::Queued
        ));
        // The caller's next edit cannot rewrite an already queued snapshot.
        value.tile = [99; 4];
        value.size = [99; 4];
        value.info = [99; 4];
        assert_eq!(value.tile, [99; 4]);
    }
    assert!(matches!(
        batch
            .push(params([2048, 7, 256, 3]), &[], 1, &|| false)
            .unwrap(),
        Push::Flush
    ));
    assert_eq!((batch.tiles.len(), batch.work, batch.copies), (8, 8, 8));
    for (tile, x) in batch
        .tiles
        .iter()
        .zip([0, 256, 512, 768, 1024, 1280, 1536, 1792])
    {
        assert_eq!(tile.params.tile, [x, 7, 256, 3]);
        assert_eq!(tile.params.size, [8192, 8192, 6, 1]);
        assert_eq!(tile.params.info, [3, 2, 19, 4]);
        assert!(tile.sources.is_empty());
    }
    drop(batch);
    let mut next = Batch::new(cache.warm_lease(), normal_limits());
    queued(&mut next, [2048, 7, 256, 3], 1);
    assert_eq!(next.tiles[0].params.tile, [2048, 7, 256, 3]);
}

#[test]
fn reduced_arena_capacity_flushes_before_the_first_unfitting_tile() {
    let mut cache = layer_tiles::LayerTileCache::default();
    let limits = Limits::new(&device_limits(256, 512)).unwrap();
    let mut batch = Batch::new(cache.warm_lease(), limits);
    queued(&mut batch, [0, 0, 16, 1], 1);
    queued(&mut batch, [16, 0, 16, 1], 1);
    assert!(matches!(
        batch
            .push(params([32, 0, 16, 1]), &[], 1, &|| false)
            .unwrap(),
        Push::Flush
    ));
    assert_eq!((batch.tiles.len(), batch.work, batch.copies), (2, 2, 2));
}

#[test]
fn exact_work_ceiling_fits_and_the_next_tile_waits_for_a_new_batch() {
    let mut cache = layer_tiles::LayerTileCache::default();
    let mut batch = Batch::new(cache.warm_lease(), normal_limits());
    queued(&mut batch, [0, 0, 16, 1], 8_388_608);
    queued(&mut batch, [16, 0, 16, 1], 8_388_608);
    assert!(matches!(
        batch
            .push(params([32, 0, 16, 1]), &[], 1, &|| false)
            .unwrap(),
        Push::Flush
    ));
    assert_eq!(
        (batch.tiles.len(), batch.work, batch.copies),
        (2, 16_777_216, 2)
    );
    drop(batch);
    let mut next = Batch::new(cache.warm_lease(), normal_limits());
    queued(&mut next, [32, 0, 16, 1], 1);
    assert_eq!(next.work, 1);
}

#[test]
fn oversized_or_overflowed_work_falls_back_without_partially_queuing() {
    for work in [16_777_217, u64::MAX] {
        let mut cache = layer_tiles::LayerTileCache::default();
        let mut batch = Batch::new(cache.warm_lease(), normal_limits());
        assert!(matches!(
            batch
                .push(params([0, 0, 16, 1]), &[], work, &|| false)
                .unwrap(),
            Push::Cold
        ));
        assert!(batch.is_empty());
        assert_eq!((batch.work, batch.copies), (0, 0));
    }
}

#[test]
fn overflowed_work_sum_flushes_before_the_overflowing_tile() {
    let mut cache = layer_tiles::LayerTileCache::default();
    let mut batch = Batch::new(cache.warm_lease(), normal_limits());
    queued(&mut batch, [0, 0, 16, 1], 1);
    assert!(matches!(
        batch
            .push(params([16, 0, 16, 1]), &[], u64::MAX, &|| false)
            .unwrap(),
        Push::Flush
    ));
    assert_eq!((batch.tiles.len(), batch.work, batch.copies), (1, 1, 1));
}

#[test]
fn exact_copy_budget_fits_then_flushes_before_a_further_copy() {
    let mut cache = layer_tiles::LayerTileCache::default();
    let mut batch = Batch::new(cache.warm_lease(), normal_limits());
    // Synthetic tall narrow rectangles isolate the command limit from the
    // eight-tile limit: each requires 2048 independent output row copies.
    queued(&mut batch, [0, 0, 3, 2048], 1);
    queued(&mut batch, [0, 2048, 3, 2048], 1);
    assert_eq!(batch.copies, 4096);
    assert!(matches!(
        batch
            .push(params([0, 4096, 16, 1]), &[], 1, &|| false)
            .unwrap(),
        Push::Flush
    ));
    assert_eq!((batch.tiles.len(), batch.work, batch.copies), (2, 2, 4096));
}

#[test]
fn a_tile_over_the_copy_budget_uses_scalar_fallback() {
    for height in [4097, u32::MAX] {
        let mut cache = layer_tiles::LayerTileCache::default();
        let mut batch = Batch::new(cache.warm_lease(), normal_limits());
        assert!(matches!(
            batch
                .push(params([0, 0, 3, height]), &[], 1, &|| false)
                .unwrap(),
            Push::Cold
        ));
        assert!(batch.is_empty());
        assert_eq!((batch.work, batch.copies), (0, 0));
    }
}

#[test]
fn overflowed_copy_sum_flushes_without_wrapping_the_command_count() {
    let mut cache = layer_tiles::LayerTileCache::default();
    let mut batch = Batch::new(cache.warm_lease(), normal_limits());
    queued(&mut batch, [0, 0, 16, 1], 1);
    assert!(matches!(
        batch
            .push(params([0, 1, 3, u32::MAX]), &[], 1, &|| false)
            .unwrap(),
        Push::Flush
    ));
    assert_eq!((batch.tiles.len(), batch.work, batch.copies), (1, 1, 1));
}

#[test]
fn clipped_right_and_bottom_tiles_charge_the_actual_output_row_copies() {
    let mut cache = layer_tiles::LayerTileCache::default();
    let mut batch = Batch::new(cache.warm_lease(), normal_limits());
    // Four actual tile shapes from a 771-square output: an interior, right
    // edge, bottom edge and corner. Packed rows require one copy; a three-
    // texel row needs one copy per row, including the three-row corner.
    for (tile, accumulated_copies) in [
        ([0, 0, 256, 256], 1),
        ([768, 0, 3, 256], 257),
        ([0, 768, 256, 3], 258),
        ([768, 768, 3, 3], 261),
    ] {
        queued(&mut batch, tile, 1);
        assert_eq!(batch.copies, accumulated_copies);
        assert_eq!(batch.tiles.last().unwrap().params.tile, tile);
    }
}

#[test]
fn a_cold_tile_preserves_queued_tiles_and_does_not_touch_cache_statistics() {
    let mut cache = layer_tiles::LayerTileCache::default();
    let mut batch = Batch::new(cache.warm_lease(), normal_limits());
    queued(&mut batch, [0, 0, 16, 1], 1);
    let missing = layer_tiles::Key([7; 32], 0, [16, 0, 16, 1]);
    assert!(matches!(
        batch
            .push(params([16, 0, 16, 1]), &[(0, missing)], 1, &|| false)
            .unwrap(),
        Push::Cold
    ));
    assert_eq!((batch.tiles.len(), batch.work, batch.copies), (1, 1, 1));
    drop(batch);
    assert_eq!(cache.stats.hits, 0);
    assert_eq!(cache.stats.misses, 0);
    assert_eq!(cache.stats.evictions, 0);
    assert_eq!(cache.stats.resident_bytes, 0);
}

#[test]
fn cancelled_admission_preserves_the_already_queued_batch() {
    let mut cache = layer_tiles::LayerTileCache::default();
    let mut batch = Batch::new(cache.warm_lease(), normal_limits());
    queued(&mut batch, [0, 0, 16, 1], 1);
    assert!(
        batch
            .push(params([16, 0, 16, 1]), &[], 1, &|| true)
            .is_err()
    );
    assert_eq!((batch.tiles.len(), batch.work, batch.copies), (1, 1, 1));
}
