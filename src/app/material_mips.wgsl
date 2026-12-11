struct Out { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32> }
@vertex fn vs_main(@builtin(vertex_index) id: u32) -> Out {
    let q=vec2<f32>(f32((id<<1u)&2u),f32(id&2u));
    return Out(vec4<f32>(q*2.-1.,0.,1.),vec2<f32>(q.x,1.-q.y));
}
@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var smp: sampler;
@fragment fn fs_main(in: Out) -> @location(0) vec4<f32> {
    return textureSampleLevel(source,smp,in.uv,0.);
}
