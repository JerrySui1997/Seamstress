struct Out {
    @builtin(position) pos:vec4<f32>, @location(0) uv:vec2<f32>
}
@vertex fn vs_main(@builtin(vertex_index) id:u32)->Out {
    let q=vec2(f32((id<<1u)&2u),f32(id&2u));
    return Out(vec4(q*2.-1.,0.,1.),vec2(q.x,1.-q.y));
}
@group(0) @binding(0) var source:texture_2d<f32>;
@group(0) @binding(1) var smp:sampler;
@group(0) @binding(2) var<uniform> transfer:vec4<f32>;
@fragment fn fs_main(i:Out)->@location(0) vec4<f32> {
    let c=textureSampleLevel(source,smp,i.uv,0.);
    if transfer.x>0.5 {
        return c;
    }
    let straight=c.rgb/max(c.a,0.00001);
    let encoded=select(1.055*pow(max(straight,vec3(0.)),vec3(1./2.4))-vec3(0.055),12.92*straight,straight<=vec3(0.0031308));
    return vec4(encoded*c.a,c.a);
}
