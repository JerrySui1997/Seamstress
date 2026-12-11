//! Bounded scalar coverage graphs. The same instructions drive GPU brush alpha.
use serde::{Deserialize, Serialize};
pub const MAX_NODES: usize = 32;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Combine {
    Multiply,
    Add,
    Subtract,
    Minimum,
    Maximum,
    Average,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum AlphaNode {
    Constant {
        value: f32,
    },
    Ellipse {
        center: [f32; 2],
        radii: [f32; 2],
        rotation_degrees: f32,
        feather: f32,
    },
    Rectangle {
        center: [f32; 2],
        half_size: [f32; 2],
        rotation_degrees: f32,
        feather: f32,
    },
    Stripes {
        frequency: f32,
        rotation_degrees: f32,
        phase: f32,
        width: f32,
        feather: f32,
    },
    Noise {
        scale: [f32; 2],
        seed: u32,
        octaves: u32,
        persistence: f32,
    },
    Levels {
        input: u32,
        low: f32,
        high: f32,
        invert: bool,
    },
    Combine {
        a: u32,
        b: u32,
        operation: Combine,
    },
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AlphaGraph {
    pub version: u32,
    pub nodes: Vec<AlphaNode>,
    pub output: u32,
}
impl Default for AlphaGraph {
    fn default() -> Self {
        Self::soft_spot()
    }
}
fn finite(v: f32, low: f32, high: f32) -> bool {
    v.is_finite() && (low..=high).contains(&v)
}
impl AlphaGraph {
    pub fn soft_spot() -> Self {
        Self {
            version: 1,
            nodes: vec![AlphaNode::Ellipse {
                center: [0.5; 2],
                radii: [0.46; 2],
                rotation_degrees: 0.,
                feather: 0.35,
            }],
            output: 0,
        }
    }
    pub fn grain(seed: u32) -> Self {
        let mut graph = Self::soft_spot();
        graph.nodes.extend([
            AlphaNode::Noise {
                scale: [20., 20.],
                seed,
                octaves: 3,
                persistence: 0.5,
            },
            AlphaNode::Levels {
                input: 1,
                low: 0.4,
                high: 0.75,
                invert: false,
            },
            AlphaNode::Combine {
                a: 0,
                b: 2,
                operation: Combine::Multiply,
            },
        ]);
        graph.output = 3;
        graph
    }
    pub fn stripes() -> Self {
        Self {
            version: 1,
            nodes: vec![AlphaNode::Stripes {
                frequency: 6.,
                rotation_degrees: 0.,
                phase: 0.,
                width: 0.45,
                feather: 0.1,
            }],
            output: 0,
        }
    }
    pub fn validate(&self) -> Result<(), String> {
        if self.version != 1
            || self.nodes.is_empty()
            || self.nodes.len() > MAX_NODES
            || self.output as usize >= self.nodes.len()
        {
            return Err("Alpha graph needs version 1, 1–32 nodes and an existing output".into());
        }
        for (index, node) in self.nodes.iter().enumerate() {
            let input = |n: u32| (n as usize) < index;
            let shape = |center: &[f32; 2], size: &[f32; 2], angle: f32, feather: f32| {
                center.iter().all(|v| finite(*v, -4., 4.))
                    && size.iter().all(|v| finite(*v, 0.0001, 4.))
                    && finite(angle, -360., 360.)
                    && finite(feather, 0., 1.)
            };
            let valid = match node {
                AlphaNode::Constant { value } => finite(*value, 0., 1.),
                AlphaNode::Ellipse {
                    center,
                    radii,
                    rotation_degrees,
                    feather,
                } => shape(center, radii, *rotation_degrees, *feather),
                AlphaNode::Rectangle {
                    center,
                    half_size,
                    rotation_degrees,
                    feather,
                } => shape(center, half_size, *rotation_degrees, *feather),
                AlphaNode::Stripes {
                    frequency,
                    rotation_degrees,
                    phase,
                    width,
                    feather,
                } => {
                    finite(*frequency, 0.1, 256.)
                        && finite(*rotation_degrees, -360., 360.)
                        && finite(*phase, -4., 4.)
                        && finite(*width, 0.0001, 1.)
                        && finite(*feather, 0., 1.)
                }
                AlphaNode::Noise {
                    scale,
                    octaves,
                    persistence,
                    ..
                } => {
                    scale.iter().all(|v| finite(*v, 0.1, 256.))
                        && (1..=6).contains(octaves)
                        && finite(*persistence, 0., 1.)
                }
                AlphaNode::Levels {
                    input: n,
                    low,
                    high,
                    ..
                } => {
                    input(*n)
                        && finite(*low, 0., 1.)
                        && finite(*high, 0., 1.)
                        && high - low >= 0.0001
                }
                AlphaNode::Combine { a, b, .. } => input(*a) && input(*b),
            };
            if !valid {
                return Err(format!(
                    "Invalid alpha node {index}; inputs must refer to earlier nodes and parameters must stay in their supported ranges"
                ));
            }
        }
        Ok(())
    }
    pub fn heap_bytes(&self) -> usize {
        self.nodes.capacity() * std::mem::size_of::<AlphaNode>()
    }
    pub fn work(&self) -> u64 {
        self.nodes
            .iter()
            .map(|n| match n {
                AlphaNode::Noise { octaves, .. } => u64::from(*octaves) * 32,
                AlphaNode::Ellipse { .. }
                | AlphaNode::Rectangle { .. }
                | AlphaNode::Stripes { .. } => 12,
                _ => 3,
            })
            .sum()
    }
    /// Header followed by four vec4 rows per topologically ordered node.
    pub(crate) fn instructions(&self) -> Result<Vec<[f32; 4]>, String> {
        self.validate()?;
        let mut rows = Vec::with_capacity(1 + 4 * self.nodes.len());
        rows.push([
            self.nodes.len() as f32,
            self.output as f32,
            self.work() as f32,
            0.,
        ]);
        for node in &self.nodes {
            let mut code = [[0.; 4]; 4];
            match node {
                AlphaNode::Constant { value } => code[1][0] = *value,
                AlphaNode::Ellipse {
                    center,
                    radii,
                    rotation_degrees,
                    feather,
                }
                | AlphaNode::Rectangle {
                    center,
                    half_size: radii,
                    rotation_degrees,
                    feather,
                } => {
                    code[0][0] = if matches!(node, AlphaNode::Ellipse { .. }) {
                        1.
                    } else {
                        2.
                    };
                    code[1] = [center[0], center[1], radii[0], radii[1]];
                    code[2] = [rotation_degrees.to_radians(), *feather, 0., 0.];
                }
                AlphaNode::Stripes {
                    frequency,
                    rotation_degrees,
                    phase,
                    width,
                    feather,
                } => {
                    code[0][0] = 3.;
                    code[1] = [*frequency, rotation_degrees.to_radians(), *phase, *width];
                    code[2][0] = *feather;
                }
                AlphaNode::Noise {
                    scale,
                    seed,
                    octaves,
                    persistence,
                } => {
                    code[0][0] = 4.;
                    code[1] = [scale[0], scale[1], *octaves as f32, *persistence];
                    code[2] = [(*seed & 65535) as f32, (*seed >> 16) as f32, 0., 0.];
                }
                AlphaNode::Levels {
                    input,
                    low,
                    high,
                    invert,
                } => {
                    code[0] = [5., *input as f32, 0., 0.];
                    code[1] = [*low, *high, u8::from(*invert) as f32, 0.];
                }
                AlphaNode::Combine { a, b, operation } => {
                    code[0] = [6., *a as f32, *b as f32, *operation as u32 as f32]
                }
            }
            rows.extend(code);
        }
        Ok(rows)
    }
    pub fn sample(&self, uv: [f32; 2]) -> Result<f32, String> {
        self.validate()?;
        if uv.iter().any(|v| !v.is_finite() || !(0. ..=1.).contains(v)) {
            return Err("Alpha sample needs UVs in 0–1".into());
        }
        let mut values = [0.; MAX_NODES];
        for (index, node) in self.nodes.iter().enumerate() {
            let v = match *node {
                AlphaNode::Constant { value } => value,
                AlphaNode::Ellipse {
                    center,
                    radii,
                    rotation_degrees,
                    feather,
                }
                | AlphaNode::Rectangle {
                    center,
                    half_size: radii,
                    rotation_degrees,
                    feather,
                } => {
                    let delta = glam::Vec2::from(uv) - glam::Vec2::from(center);
                    let angle = rotation_degrees.to_radians();
                    let q = glam::Vec2::new(
                        angle.cos() * delta.x + angle.sin() * delta.y,
                        -angle.sin() * delta.x + angle.cos() * delta.y,
                    ) / glam::Vec2::from(radii);
                    let distance = if matches!(node, AlphaNode::Ellipse { .. }) {
                        q.length()
                    } else {
                        q.abs().max_element()
                    };
                    if feather == 0. {
                        f32::from(distance < 1.)
                    } else {
                        1. - smooth(1. - feather, 1., distance)
                    }
                }
                AlphaNode::Stripes {
                    frequency,
                    rotation_degrees,
                    phase,
                    width,
                    feather,
                } => {
                    let angle = rotation_degrees.to_radians();
                    let at = (uv[0] * angle.cos() + uv[1] * angle.sin()) * frequency + phase;
                    let distance = ((at - at.floor()) - 0.5).abs() * 2.;
                    if feather == 0. {
                        f32::from(distance < width)
                    } else {
                        1. - smooth(width * (1. - feather), width, distance)
                    }
                }
                AlphaNode::Noise {
                    scale,
                    seed,
                    octaves,
                    persistence,
                } => {
                    let mut at = glam::Vec2::from(uv) * glam::Vec2::from(scale);
                    let mut weight = 1.;
                    let mut total = 0.;
                    let mut weights = 0.;
                    for octave in 0..octaves {
                        total += noise(at, seed.wrapping_add(octave.wrapping_mul(1013))) * weight;
                        weights += weight;
                        weight *= persistence;
                        at *= 2.;
                    }
                    total / weights
                }
                AlphaNode::Levels {
                    input,
                    low,
                    high,
                    invert,
                } => {
                    let v = ((values[input as usize] - low) / (high - low)).clamp(0., 1.);
                    if invert { 1. - v } else { v }
                }
                AlphaNode::Combine { a, b, operation } => {
                    let (a, b) = (values[a as usize], values[b as usize]);
                    match operation {
                        Combine::Multiply => a * b,
                        Combine::Add => a + b,
                        Combine::Subtract => a - b,
                        Combine::Minimum => a.min(b),
                        Combine::Maximum => a.max(b),
                        Combine::Average => (a + b) * 0.5,
                    }
                }
            };
            values[index] = v.clamp(0., 1.);
        }
        Ok(values[self.output as usize])
    }
}
fn smooth(low: f32, high: f32, value: f32) -> f32 {
    if low >= high {
        return f32::from(value >= high);
    }
    let t = ((value - low) / (high - low)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}
fn hash(x: i32, y: i32, seed: u32) -> f32 {
    let mut v = (x as u32).wrapping_mul(0x8da6b343) ^ (y as u32).wrapping_mul(0xd8163841) ^ seed;
    v = (v ^ (v >> 16)).wrapping_mul(0x7feb352d);
    v = (v ^ (v >> 15)).wrapping_mul(0x846ca68b);
    v ^= v >> 16;
    (v >> 8) as f32 / 16777216.
}
fn noise(at: glam::Vec2, seed: u32) -> f32 {
    let base = at.floor();
    let f = at - base;
    let t = f * f * (glam::Vec2::splat(3.) - f * 2.);
    let [x, y] = base.as_ivec2().to_array();
    let a = hash(x, y, seed) * (1. - t.x) + hash(x + 1, y, seed) * t.x;
    let b = hash(x, y + 1, seed) * (1. - t.x) + hash(x + 1, y + 1, seed) * t.x;
    a * (1. - t.y) + b * t.y
}
