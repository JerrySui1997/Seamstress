diagnostic(off, derivative_uniformity);
struct Params { v: array<vec4<f32>, 6> }
@group(0) @binding(0) var<uniform> p: Params;
@group(0) @binding(1) var base_map: texture_2d<f32>;
@group(0) @binding(2) var normal_map: texture_2d<f32>;
@group(0) @binding(3) var rough_map: texture_2d<f32>;
@group(0) @binding(4) var metal_map: texture_2d<f32>;
@group(0) @binding(5) var height_map: texture_2d<f32>;
@group(0) @binding(6) var ao_map: texture_2d<f32>;
@group(0) @binding(7) var smp: sampler;
const PI: f32 = 3.14159265;
struct VertexOut { @builtin(position) pos: vec4<f32>, @location(0) screen: vec2<f32> }
@vertex fn vs_main(@builtin(vertex_index) id: u32) -> VertexOut {
    let q=vec2<f32>(f32((id<<1u)&2u),f32(id&2u))*2.-1.;
    return VertexOut(vec4<f32>(q,0.,1.),q);
}
fn srgb(c: vec3<f32>) -> vec3<f32> {
    return select(c*12.92,1.055*pow(max(c,vec3<f32>(0.)),vec3<f32>(1./2.4))-0.055,c>=vec3<f32>(0.0031308));
}
fn linear(c: vec3<f32>) -> vec3<f32> {
    return select(c/12.92,pow((c+0.055)/1.055,vec3<f32>(2.4)),c>=vec3<f32>(0.04045));
}
fn output(c: vec3<f32>) -> vec4<f32> { return vec4<f32>(select(c,linear(c),p.v[5].w>0.5),1.); }
fn height_at(uv: vec2<f32>) -> f32 { return textureSampleLevel(height_map,smp,uv,0.).r; }
fn relief_uv(hit: vec3<f32>, aspect: f32) -> vec2<f32> { return vec2<f32>(hit.x/2.3+0.5,0.5-hit.y/(2.3*aspect)); }
fn brdf(n: vec3<f32>,v: vec3<f32>,l: vec3<f32>,base: vec3<f32>,r: f32,m: f32) -> vec3<f32> {
    let h=normalize(v+l); let nl=max(dot(n,l),0.); let nv=max(dot(n,v),0.001); let nh=max(dot(n,h),0.); let vh=max(dot(v,h),0.);
    let a=r*r; let aa=a*a; let d=nh*nh*(aa-1.)+1.; let D=aa/(PI*d*d+0.0001);
    let k=(r+1.)*(r+1.)/8.; let G=nv/(nv*(1.-k)+k)*nl/(nl*(1.-k)+k);
    let F=mix(vec3<f32>(0.04),base,m)+(1.-mix(vec3<f32>(0.04),base,m))*pow(1.-vh,5.);
    return ((1.-F)*(1.-m)*base/PI+F*D*G/(4.*nv*nl+0.001))*nl;
}
@fragment fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    let screen=in.screen; let aspect=p.v[0].x; let yaw=p.v[0].y; let pitch=p.v[0].z;
    let tiling=p.v[1].x; let shape=p.v[3].x;
    let forward=vec3<f32>(sin(yaw)*cos(pitch),sin(pitch),cos(yaw)*cos(pitch));
    let right=normalize(cross(vec3<f32>(0.,1.,0.),forward)); let up=cross(forward,right);
    let ro=forward*p.v[0].w-right*p.v[4].x-up*p.v[4].y;
    let rd=normalize(-forward+screen.x*aspect*0.44*right+screen.y*0.44*up);
    var t=-1.; var n=vec3<f32>(0.,0.,1.); var T=vec3<f32>(1.,0.,0.); var B=vec3<f32>(0.,1.,0.); var uv=vec2<f32>(0.);
    if shape<0.5 {
        let b=dot(ro,rd); let c=dot(ro,ro)-1.; let d=b*b-c;
        if d>=0. { t=-b-sqrt(d); let hit=ro+rd*t; n=normalize(hit); uv=vec2<f32>(0.5-atan2(hit.z,hit.x)/(2.*PI),acos(clamp(hit.y,-1.,1.))/PI); T=normalize(vec3<f32>(hit.z,0.,-hit.x)+vec3<f32>(0.00001,0.,0.)); B=cross(n,T); }
    } else if shape<1.5 {
        if abs(rd.z)>0.0001 { t=-ro.z/rd.z; let hit=ro+rd*t; if max(abs(hit.x),abs(hit.y))>1.15 {t=-1.;} uv=vec2<f32>(hit.x/2.3+0.5,0.5-hit.y/2.3); n=vec3<f32>(0.,0.,select(-1.,1.,rd.z<0.)); }
    } else if shape>2.5 {
        let extent=max(p.v[2].w,0.00001); let dim=vec2<f32>(textureDimensions(height_map)); let image_aspect=dim.y/max(dim.x,1.);
        let inv=1./select(vec3<f32>(0.000001),rd,abs(rd)>vec3<f32>(0.000001)); let bounds=vec3<f32>(1.15,1.15*image_aspect,extent);
        let a=(-bounds-ro)*inv; let b=(bounds-ro)*inv; let enter=min(a,b); let leave=max(a,b);
        let near_t=max(max(max(enter.x,enter.y),enter.z),0.); let far_t=min(min(leave.x,leave.y),leave.z);
        if far_t>near_t {
            var previous=near_t; var hit=ro+rd*previous; var old=hit.z-(height_at(relief_uv(hit,image_aspect)*tiling)-0.5)*p.v[2].w;
            for(var step=1;step<=128;step++) {
                let candidate=mix(near_t,far_t,f32(step)/128.); hit=ro+rd*candidate;
                let value=hit.z-(height_at(relief_uv(hit,image_aspect)*tiling)-0.5)*p.v[2].w;
                if old*value<=0. {
                    var low=previous; var high=candidate;
                    for(var refine=0;refine<8;refine++) { let mid=(low+high)*0.5; let h=ro+rd*mid; let f=h.z-(height_at(relief_uv(h,image_aspect)*tiling)-0.5)*p.v[2].w; if f*old>0. {low=mid;} else {high=mid;} }
                    t=(low+high)*0.5; hit=ro+rd*t; if abs(hit.x)>1.15 || abs(hit.y)>1.15*image_aspect {t=-1.;} uv=relief_uv(hit,image_aspect); break;
                }
                old=value; previous=candidate;
            }
        }
    } else {
        let inv=1./rd; let a=(-vec3<f32>(0.78)-ro)*inv; let b=(vec3<f32>(0.78)-ro)*inv; let lo=min(a,b); let hi=max(a,b); t=max(max(lo.x,lo.y),lo.z); if t>min(min(hi.x,hi.y),hi.z) {t=-1.;}
        let hit=ro+rd*t; let q=abs(hit);
        if q.x>q.y && q.x>q.z {n=vec3<f32>(sign(hit.x),0.,0.); T=vec3<f32>(0.,0.,-sign(hit.x)); B=vec3<f32>(0.,1.,0.);}
        else if q.y>q.z {n=vec3<f32>(0.,sign(hit.y),0.); T=vec3<f32>(1.,0.,0.); B=vec3<f32>(0.,0.,-sign(hit.y));}
        else {n=vec3<f32>(0.,0.,sign(hit.z)); T=vec3<f32>(sign(hit.z),0.,0.); B=vec3<f32>(0.,1.,0.);}
        uv=vec2<f32>(dot(hit,T),-dot(hit,B))/1.56+0.5;
    }
    var bg=mix(vec3<f32>(0.065,0.077,0.097),vec3<f32>(0.12,0.139,0.163),screen.y*0.5+0.5); bg*=1.-0.15*length(screen*vec2<f32>(aspect,1.));
    if t<=0. {return output(bg);}
    uv*=tiling;
    let dx_uv=dpdx(uv); let dy_uv=dpdy(uv);
    let tex=textureSampleGrad(base_map,smp,uv,dx_uv,dy_uv); var base=tex.rgb; var alpha=tex.a;
    if p.v[3].z>0.5 {base=vec3<f32>(0.46); alpha=1.;}
    if p.v[3].y>0.5 {return output(mix(bg,srgb(base),alpha));}
    let r=clamp(select(p.v[1].w,textureSampleGrad(rough_map,smp,uv,dx_uv,dy_uv).r,p.v[4].w>0.5),0.04,1.);
    let m=select(p.v[2].x,textureSampleGrad(metal_map,smp,uv,dx_uv,dy_uv).r,p.v[5].x>0.5);
    var local=vec3<f32>(0.,0.,1.);
    if p.v[4].z>0.5 {local=textureSampleGrad(normal_map,smp,uv,dx_uv,dy_uv).xyz*2.-1.; local=normalize(vec3<f32>(local.xy*p.v[2].y,local.z));}
    if p.v[5].y>0.5 && p.v[2].z>0. {
        let px=1./vec2<f32>(textureDimensions(height_map));
        let dx=(height_at(uv+vec2<f32>(px.x,0.))-height_at(uv-vec2<f32>(px.x,0.)))/(2.*px.x);
        let dy=(height_at(uv+vec2<f32>(0.,px.y))-height_at(uv-vec2<f32>(0.,px.y)))/(2.*px.y);
        local=normalize(local+vec3<f32>(-dx,dy,0.)*p.v[2].z);
    }
    n=normalize(T*local.x+B*local.y+n*local.z);
    let v=-rd; let angle=p.v[1].y; var l=normalize(vec3<f32>(sin(angle)*1.5,1.4,cos(angle)*1.5));
    let warm=select(vec3<f32>(1.,0.96,0.90),vec3<f32>(1.1,1.05,0.94),p.v[3].w==1.);
    if p.v[3].w==2. {l=normalize(vec3<f32>(sin(angle)*2.,0.25,cos(angle)*2.));}
    let ao=select(1.,textureSampleGrad(ao_map,smp,uv,dx_uv,dy_uv).r,p.v[5].z>0.5);
    let ambient=mix(vec3<f32>(0.16,0.20,0.27),vec3<f32>(0.38,0.42,0.47),n.y*0.5+0.5);
    var result=base*ambient*(1.-m)*ao;
    result+=brdf(n,v,l,base,r,m)*warm*3.; result+=brdf(n,v,normalize(vec3<f32>(-l.z,0.6,-l.x)),base,r,m)*vec3<f32>(0.65,0.77,1.)*0.85;
    let refl=reflect(-v,n); let broad=pow(max(dot(refl,l),0.),mix(120.,1.5,r)); result+=mix(vec3<f32>(0.04),base,m)*broad*(1.-r*0.65)*ao;
    result*=exp2(p.v[1].z); result=result/(vec3<f32>(1.)+result*0.35);
    return output(mix(bg,srgb(result),alpha));
}
