use super::*;
impl Program<'_> {
    pub(super) fn compile_sampled_source(
        &mut self,
        stroke: &Stroke,
        gpu: &mut StrokeGpu,
        cancel: &dyn Fn() -> bool,
    ) -> Result<(), String> {
        let Some(sampling) = &stroke.sampling else {
            return Ok(());
        };
        if !stroke.mode.samples_material() {
            return Err("Sampling source requires a material sampling mode".into());
        }
        let capture = sampling
            .capture
            .as_ref()
            .ok_or("Material source has not been captured")?;
        sampling.settings.validate()?;
        capture.validate(self.project)?;
        let mut low = [-1.; 8];
        let mut high = [0.; 8];
        for (&channel, key) in &capture.images {
            if cancel() {
                return Err("Material replay cancelled".into());
            }
            let id = self.image_controlled(Some(key), cancel)?;
            low[channel as usize] = (id & 65535) as f32;
            high[channel as usize] = (id >> 16) as f32;
        }
        let knots = sampling.knots.as_slice();
        let rows = 7usize
            .checked_add(knots.len())
            .ok_or("Sampling header overflow")?;
        if self
            .packed_data_len()
            .checked_add(rows)
            .is_none_or(|n| n > self.resource_limit / 16)
        {
            return Err("Sampling source exceeds GPU material capacity".into());
        }
        self.data
            .try_reserve_exact(rows)
            .map_err(|_| "Sampling header allocation failed")?;
        let base = self.data.len() as u32;
        gpu.source = [base + 1, base + 7, knots.len() as u32, 0];
        self.data.push([
            capture.resolution[0] as f32,
            capture.resolution[1] as f32,
            capture.rect[0] as f32,
            capture.rect[1] as f32,
        ]);
        self.data.push([
            capture.rect[2] as f32,
            capture.rect[3] as f32,
            sampling.settings.blur_radius_texels / stroke.reference_resolution[0] as f32,
            sampling.settings.blur_radius_texels / stroke.reference_resolution[1] as f32,
        ]);
        self.data.push([
            sampling.settings.smudge_pull,
            stroke.reference_resolution[0] as f32,
            stroke.reference_resolution[1] as f32,
            0.,
        ]);
        self.data.push([low[0], low[1], low[2], low[3]]);
        self.data.push([low[4], low[5], low[6], low[7]]);
        self.data.push([high[0], high[1], high[2], high[3]]);
        self.data.push([high[4], high[5], high[6], high[7]]);
        self.data.extend(knots);
        Ok(())
    }
}
