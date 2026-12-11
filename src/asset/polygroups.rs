//! Review colours for mesh-bound face selections.
use super::AssetProject;

pub const UNASSIGNED: [u8; 3] = [44, 46, 50];
pub const OVERLAP: [u8; 3] = [255, 0, 216];

pub fn color(id: u64) -> [u8; 3] {
    // Permute IDs across a wide RGB range, keeping the two status colours reserved.
    const SIDE: u64 = 192;
    let index = (id % (SIDE * SIDE * SIDE) * 4_688_581) % (SIDE * SIDE * SIDE);
    [
        48 + (index % SIDE) as u8,
        48 + (index / SIDE % SIDE) as u8,
        48 + (index / SIDE / SIDE) as u8,
    ]
}

pub(crate) fn packed_colors(project: &AssetProject) -> Vec<u32> {
    let mut colors = vec![pack(UNASSIGNED); project.mesh.triangles.len().max(1)];
    let mut owners = vec![None; colors.len()];
    for selection in &project.selections {
        let color = pack(color(selection.id));
        for &triangle in &selection.triangles {
            let index = triangle as usize;
            match owners[index] {
                None => {
                    owners[index] = Some(selection.id);
                    colors[index] = color;
                }
                Some(id) if id != selection.id => colors[index] = pack(OVERLAP),
                _ => {}
            }
        }
    }
    colors
}

fn pack([r, g, b]: [u8; 3]) -> u32 {
    u32::from_le_bytes([r, g, b, 0])
}
