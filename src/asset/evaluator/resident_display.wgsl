@group(0) @binding(0) var canonical: texture_2d<f32>;
@group(0) @binding(1) var display: texture_storage_2d<rgba16float, write>;
@group(0) @binding(2) var<storage, read_write> status: array<atomic<u32>>;
@group(0) @binding(3) var<uniform> config: vec4<u32>;

// Preserve native upload rounding, including halfway values and subnormals.
fn native_half(value: f32) -> f32 {
    let bits = bitcast<u32>(clamp(value, -65504.0, 65504.0));
    let sign = (bits >> 16u) & 0x8000u;
    let exponent = i32((bits >> 23u) & 255u) - 127 + 15;
    let mantissa = bits & 0x7fffffu;
    if exponent < -10 { return unpack2x16float(sign).x; }
    if exponent <= 0 {
        let half = sign | (((mantissa | 0x800000u) + (1u << u32(13 - exponent))) >> u32(14 - exponent));
        return unpack2x16float(half).x;
    }
    let half = sign | ((u32(exponent) << 10u) + ((mantissa + 0x1000u) >> 13u));
    return unpack2x16float(half).x;
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= textureDimensions(canonical)) { return; }
    var value = textureLoad(canonical, vec2<i32>(id.xy), 0);
    if !all(abs(value) <= vec4<f32>(3.402823466e+38)) {
        atomicOr(&status[0], 1u);
    }
    if config.y != 0u && value.x < 1.0 {
        atomicOr(&status[1], 1u);
    }
    if config.x != 0u {
        value = vec4<f32>(select(pow((value.rgb + 0.055) / 1.055, vec3<f32>(2.4)), value.rgb / 12.92, value.rgb <= vec3<f32>(0.04045)), value.a);
    }
    textureStore(display, vec2<i32>(id.xy), vec4<f32>(native_half(value.x), native_half(value.y), native_half(value.z), native_half(value.w)));
}
