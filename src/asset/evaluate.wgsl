override HAS_PAINT: bool = true;
override HAS_PAINT_BASE: bool = false;
override HAS_CLONE: bool = true;
override NEEDS_SURFACE: bool = true;
override NEEDS_HEIGHT: bool = true;
override HAS_PROJECTOR: bool = false;
override HAS_SAMPLING: bool = false;
override HAS_PROCEDURAL: bool = false;
override HAS_EFFECTS: bool = false;
override HAS_SPATIAL: bool = false;
override HAS_PROTECTION: bool = false;
override HAS_MIXING: bool = false;
// The generic filter-stage entry evaluates every mask kind. Main variants
// explicitly disable this branch when no active generator was compiled.
override HAS_MESH_GENERATORS: bool = true;
override HAS_OBJECT_PROJECTION: bool = false;
struct Node  {
    values:array<vec4<f32>,8>,kind:vec4<u32>,config:vec4<f32>,projection:vec4<f32>,images:array<vec4<u32>,2>,mask:vec4<u32>,strokes:vec4<u32>,effects:vec4<u32>
}
struct Stroke  {
    values:array<vec4<f32>,8>,range:vec4<u32>,config:vec4<f32>,clone_data:vec4<f32>,channels:vec4<u32>,reach:vec4<f32>,source:vec4<u32>,protection:vec4<u32>,excluded:vec4<u32>
}
struct Stamp  {
    point:vec4<f32>,normal:vec4<f32>,uv:vec4<f32>,dynamics:vec4<f32>,plane_u:vec4<f32>,plane_v:vec4<f32>,plane_depth:vec4<f32>
}
struct Triangle  {
    positions:array<vec4<f32>,3>,uvs:array<vec4<f32>,3>,normals:array<vec4<f32>,3>
}
struct Params  {
    size:vec4<u32>,tile:vec4<u32>,info:vec4<u32>
}
@group(0) @binding(0) var<uniform> params:Params;
@group(0) @binding(1) var<storage,read> nodes:array<Node>;
@group(0) @binding(2) var<storage,read> strokes:array<Stroke>;
@group(0) @binding(3) var<storage,read> stamps:array<Stamp>;
@group(0) @binding(4) var<storage,read> data:array<vec4<f32>>;
@group(0) @binding(5) var<storage,read> triangles:array<Triangle>;
@group(0) @binding(6) var<storage,read_write> output:array<vec4<f32>>;
@group(0) @binding(7) var<storage,read> uv_bins:array<vec4<u32>>;
@group(0) @binding(8) var<storage,read> cached_sources:array<vec4<f32>>;
const NONE=0xffffffffu;
fn decode(v:vec3<f32>)->vec3<f32> {
    return select(v/12.92,pow((v+vec3(0.055))/1.055,vec3(2.4)),v>vec3(0.04045));
}
fn encode(v:vec3<f32>)->vec3<f32> {
    return select(v*12.92,1.055*pow(max(v,vec3(0.)),vec3(1./2.4))-vec3(0.055),v>vec3(0.0031308));
}
fn color(c:u32)->bool {
    return c==0u || c==6u;
}
fn work(v:vec4<f32>,c:u32)->vec4<f32> {
    if color(c) {
        return vec4(decode(v.rgb),v.a);
    }
    return v;
}
fn initial(c:u32)->vec3<f32> {
    switch c {
        case 0u: {
            return decode(vec3(0.5));
        }
        case 1u: {
            return vec3(0.65);
        }
        case 3u: {
            return vec3(0.,0.,1.);
        }
        case 5u,7u: {
            return vec3(1.);
        }
        default: {
            return vec3(0.);
        }
    }
}
fn filtered_image_at(id:u32,uv:vec2<f32>,repeat:bool,c:u32,filter_coverage:bool)->vec4<f32> {
    if id==NONE {
        return vec4(1.);
    }
    if !repeat && (any(uv<vec2(0.)) || any(uv>vec2(1.))) {
        return vec4(0.);
    }
    let header=data[id];
    let size=vec2<i32>(header.yz);
    let p=vec2(uv.x,1.-uv.y)*header.yz-vec2(0.5);
    let base=vec2<i32>(floor(p));
    let f=fract(p);
    var samples:array<vec4<f32>,4>;
    for(var i=0u;i<4u;i++) {
        var q=base+vec2<i32>(i32(i%2u),i32(i/2u));
        if repeat {
            q=((q%size)+size)%size;
        }
        else {
            q=clamp(q,vec2(0),size-vec2(1));
        }
        let offset=u32(header.x)+(u32(header.w)<<16u);
        samples[i]=work(data[offset+u32(q.y*size.x+q.x)],c);
        if filter_coverage {
            samples[i]=vec4(samples[i].rgb*samples[i].a,samples[i].a);
        }
    }
    let filtered=mix(mix(samples[0],samples[1],f.x),mix(samples[2],samples[3],f.x),f.y);
    if filter_coverage {
        if filtered.a<=0. { return vec4(0.); }
        return vec4(filtered.rgb/filtered.a,filtered.a);
    }
    return filtered;
}
fn image_at(id:u32,uv:vec2<f32>,repeat:bool,c:u32)->vec4<f32> {
    return filtered_image_at(id,uv,repeat,c,color(c));
}
fn uv_projection_sample(image:u32, placement:vec4<f32>, angle:f32, repeat:bool, uv:vec2<f32>, c:u32)->vec4<f32> {
    if image==NONE { return vec4(0.); }
    let delta=uv-vec2(0.5)-placement.xy;
    let projected=vec2(cos(angle)*delta.x-sin(angle)*delta.y,sin(angle)*delta.x+cos(angle)*delta.y)/placement.zw+vec2(0.5);
    let value=image_at(image,projected,repeat,c);
    if c==3u {
        if value.a<=0. { return vec4(0.); }
        return vec4(normalize(value.rgb*2.-vec3(1.)),value.a);
    }
    return value;
}
fn base_axis(uv:f32,size:f32,include_boundary:bool)->vec3<f32> {
    let p=uv*size-0.5;
    if abs(p-round(p))<0.0005 || (include_boundary && (uv==0. || uv==1.)) {
        return vec3(uv,uv,0.);
    }
    let frozen=clamp(p,0.,size-1.);
    return vec3((floor(frozen)+0.5)/size,(ceil(frozen)+0.5)/size,fract(frozen));
}
fn paint_base_at(address:u32,image:u32,uv:vec2<f32>,c:u32)->vec4<f32> {
    if !HAS_PAINT_BASE || address==0u || image==NONE || any(uv<vec2(0.)) || any(uv>vec2(1.)) {
        return vec4(0.);
    }
    let placement=data[address-1u];
    let capture=data[address];
    let repeated=capture.w!=0.;
    let angle=-capture.z;
    let authored=all(vec2<f32>(params.size.xy)==capture.xy);
    if authored && !HAS_CLONE {
        return uv_projection_sample(image,placement,angle,repeated,uv,c);
    }
    // Keep the physical Height derivative at the authored grid's boundaries.
    let height_boundary=authored && c==4u;
    let x=base_axis(uv.x,capture.x,height_boundary);
    let y=base_axis(uv.y,capture.y,height_boundary);
    if x.z==0. && y.z==0. {
        return uv_projection_sample(image,placement,angle,repeated,vec2(x.x,y.x),c);
    }
    let width=select(1u,2u,x.z>0.);
    let height=select(1u,2u,y.z>0.);
    var filtered=vec4(0.);
    for(var tap=0u;tap<width*height;tap++) {
        let right=(tap%width)!=0u;
        let bottom=(tap/width)!=0u;
        let at=vec2(select(x.x,x.y,right),select(y.x,y.y,bottom));
        let weight=select(1.-x.z,x.z,right)*select(1.-y.z,y.z,bottom);
        filtered+=premultiply(uv_projection_sample(image,placement,angle,repeated,at,c))*weight;
    }
    var result=unpremultiply(filtered);
    if c==3u && result.a>0. {
        let direction=result.rgb;
        result=vec4(select(vec3(0.,0.,1.),normalize(direction),dot(direction,direction)>1e-12),result.a);
    }
    return result;
}
struct Surface  {
    position:vec3<f32>,normal:vec3<f32>,triangle:u32,component:u32,du:vec3<f32>,dv:vec3<f32>,part:u32
}
fn surface(uv:vec2<f32>)->Surface {
    var hit:Surface;
    hit.triangle=NONE;
    hit.component=NONE;
    hit.part=NONE;
    hit.normal=vec3(0.,0.,1.);
    hit.du=vec3(1.,0.,0.);
    hit.dv=vec3(0.,1.,0.);
    if !NEEDS_SURFACE { return hit; }
    let bin=vec2<u32>(clamp(floor(uv*f32(params.info.w)),vec2(0.),vec2(f32(params.info.w-1u))));
    let header=data[params.info.z+bin.y*params.info.w+bin.x];
    for(var j=0u;j<u32(header.y);j++) {
        let i=u32(data[u32(header.x)+j].x);
        let t=triangles[i];
        if u32(t.uvs[0].z)!=params.info.y {
            continue;
        }
        let a=t.uvs[0].xy;
        let b=t.uvs[1].xy-a;
        let c=t.uvs[2].xy-a;
        let p=uv-a;
        let det=b.x*c.y-b.y*c.x;
        if abs(det)<1e-12 {
            continue;
        }
        let v=(p.x*c.y-p.y*c.x)/det;
        let w=(b.x*p.y-b.y*p.x)/det;
        let u=1.-v-w;
        if min(u,min(v,w)) < -0.000001 {
            continue;
        }
        hit.position=t.positions[0].xyz*u+t.positions[1].xyz*v+t.positions[2].xyz*w;
        hit.normal=normalize(t.normals[0].xyz*u+t.normals[1].xyz*v+t.normals[2].xyz*w);
        hit.triangle=u32(t.uvs[0].w);
        hit.component=u32(t.positions[0].w);
        hit.part=u32(t.normals[0].w);
        let e1=t.positions[1].xyz-t.positions[0].xyz;
        let e2=t.positions[2].xyz-t.positions[0].xyz;
        hit.du=(e1*c.y-e2*b.y)/det;
        hit.dv=(e2*b.x-e1*c.x)/det;
        break;
    }
    return hit;
}
fn rnm(a:vec3<f32>,b:vec3<f32>)->vec3<f32> {
    let t=a+vec3(0.,0.,1.);
    let u=b*vec3(-1.,-1.,1.);
    return normalize(t*dot(t,u)/max(t.z,0.00001)-u);
}
// Straight-alpha source-over. Group accumulators begin transparent, unlike root.
fn composite(dst:vec4<f32>,src:vec4<f32>,mode:u32,c:u32)->vec4<f32> {
    // Transparent paint/groups carry no direction: never normalize their RGB.
    if src.a<=0. { return dst; }
    if dst.a<=0. { return src; }
    let alpha=src.a+dst.a*(1.-src.a);
    if alpha<1e-8 {
        return vec4(0.);
    }
    var value=src.rgb;
    switch mode {
        case 1u: {
            value=dst.rgb*src.rgb;
        }
        case 2u: {
            value=dst.rgb+src.rgb;
        }
        case 3u: {
            value=vec3(1.)-(vec3(1.)-dst.rgb)*(vec3(1.)-src.rgb);
        }
        case 4u: {
            value=select(2.*dst.rgb*src.rgb,vec3(1.)-2.*(vec3(1.)-dst.rgb)*(vec3(1.)-src.rgb),dst.rgb>vec3(0.5));
        }
        default: {
        }
    }
    if HAS_MIXING {
        switch mode {
            case 5u: {value=dst.rgb-src.rgb;}
            case 6u: {value=abs(dst.rgb-src.rgb);}
            case 7u: {value=min(dst.rgb,src.rgb);}
            case 8u: {value=max(dst.rgb,src.rgb);}
            case 9u: {value=(dst.rgb+src.rgb)*0.5;}
            case 10u: {value=dst.rgb+src.rgb-2.*dst.rgb*src.rgb;}
            default: {}
        }
    }
    if c==3u {
        let a=normalize(dst.rgb);let b=normalize(src.rgb);
        value=rnm(a,b);
        if HAS_MIXING {
            switch mode {
                case 17u: {value=vec3(a.xy+b.xy,a.z*b.z);}
                case 18u: {value=a+b;}
                case 19u: {value=b;}
                default: {}
            }
            if mode>=17u {value=select(vec3(0.,0.,1.),normalize(value),dot(value,value)>1e-12);}
        }
    }
    let rgb=(src.rgb*src.a*(1.-dst.a)+value*src.a*dst.a+dst.rgb*dst.a*(1.-src.a))/alpha;
    return vec4(rgb,alpha);
}
// xyz = source UV and inside flag. Camera and placement belong to this stroke.
fn has_projector(s:Stroke)->bool {return s.clone_data.z!=0. || s.clone_data.w!=0.;}
fn projector_base(s:Stroke)->u32 {return u32(s.clone_data.z)+(u32(s.clone_data.w)<<16u)-1u;}
fn projector_uv(s:Stroke,hit:Surface)->vec3<f32> {
    if hit.triangle==NONE {return vec3(0.);}
    let base=projector_base(s);
    let flags=data[base+8u];
    if flags.w>0.5 && dot(hit.normal,data[base+9u].xyz-hit.position)<=0. {return vec3(0.);}
    let clip=mat4x4<f32>(data[base],data[base+1u],data[base+2u],data[base+3u])*vec4(hit.position,1.);
    if !(clip.w>0. && clip.z>=0. && clip.z<=clip.w && all(abs(clip.xy)<=vec2(clip.w))) {return vec3(0.);}
    let placement=data[base+4u];let angle=data[base+5u];
    var delta=clip.xy/clip.w*0.5;
    if angle.z<0.5 {delta-=placement.xy;}
    var uv=vec2(angle.x*delta.x+angle.y*delta.y,-angle.y*delta.x+angle.x*delta.y)/placement.zw+vec2(0.5);
    if angle.z<0.5 && (any(uv<vec2(0.)) || any(uv>vec2(1.))) {return vec3(0.);}
    // Bound repeated coordinates before image_at multiplies by dimensions and
    // converts to i32 texel indices. Legal extreme placement can exceed i32.
    if angle.z>0.5 {uv=fract(uv-vec2(0.5)+data[base+13u].xy);}
    return vec3(uv,1.);
}
fn stencil_at(id:u32,uv:vec2<f32>,repeat:bool,flags:vec4<f32>)->f32 {
    let header=data[id];let size=vec2<i32>(header.yz);
    let p=vec2(uv.x,1.-uv.y)*header.yz-vec2(0.5);
    let base=vec2<i32>(floor(p));let f=fract(p);
    let offset=u32(header.x)+(u32(header.w)<<16u);
    var samples:array<f32,4>;
    for(var i=0u;i<4u;i++) {
        var q=base+vec2<i32>(i32(i%2u),i32(i/2u));
        if repeat {q=((q%size)+size)%size;} else {q=clamp(q,vec2(0),size-vec2(1));}
        let rgba=data[offset+u32(q.y*size.x+q.x)];let alpha=clamp(rgba.a,0.,1.);
        var value=clamp(dot(rgba.rgb,vec3(0.2126,0.7152,0.0722)),0.,1.);
        if flags.x>0.5 {value=alpha;}
        if flags.y>0.5 {value=1.-value;}
        samples[i]=value*select(alpha,1.,flags.x>0.5);
    }
    // Filter coverage, so transparent RGB cannot create a phantom stencil edge.
    return mix(mix(samples[0],samples[1],f.x),mix(samples[2],samples[3],f.x),f.y);
}
fn projector_coverage(s:Stroke,hit:Surface)->f32 {
    if !HAS_PROJECTOR || !has_projector(s) {return 1.;}
    let uv=projector_uv(s,hit);if uv.z==0. {return 0.;}
    let base=projector_base(s);let angle=data[base+5u];
    if angle.w<0. {return 1.;}
    let flags=data[base+8u];
    let image=u32(angle.w)+(u32(data[base+10u].z)<<16u);
    return stencil_at(image,uv.xy,angle.z>0.5,flags)*flags.z;
}
fn projected_paint(s:Stroke,hit:Surface,c:u32,fallback:vec4<f32>)->vec4<f32> {
    let base=projector_base(s);let uv=projector_uv(s,hit);
    if uv.z==0. {return vec4(0.);}
    let id=data[base+6u+c/4u][c%4u];if id<0. {return fallback;}
    let image=u32(id)+(u32(data[base+11u+c/4u][c%4u])<<16u);
    var value=image_at(image,uv.xy,data[base+5u].z>0.5,c);
    if c==4u {value=vec4(vec3((clamp(value.r,0.,1.)-data[base+10u].y)*data[base+10u].x),value.a);}
    if c==3u {
        let n=value.rgb*2.-vec3(1.);var normal=vec3(0.,0.,1.);
        if dot(n,n)>1e-12 {normal=normalize(n);}
        value=vec4(normal,value.a);
    }
    return value;
}
fn alpha_hash(cell:vec2<i32>,seed:u32)->f32 {
    var v=bitcast<u32>(cell.x)*0x8da6b343u ^ bitcast<u32>(cell.y)*0xd8163841u ^ seed;
    v=(v^(v>>16u))*0x7feb352du;v=(v^(v>>15u))*0x846ca68bu;v=v^(v>>16u);
    return f32(v>>8u)/16777216.;
}
fn alpha_noise(p:vec2<f32>,seed:u32)->f32 {
    let base=vec2<i32>(floor(p));let f=fract(p);let t=f*f*(vec2(3.)-2.*f);
    return mix(mix(alpha_hash(base,seed),alpha_hash(base+vec2(1,0),seed),t.x),mix(alpha_hash(base+vec2(0,1),seed),alpha_hash(base+vec2(1,1),seed),t.x),t.y);
}
fn alpha_soft_edge(low:f32,high:f32,value:f32)->f32 {
    if low>=high {return select(0.,1.,value>=high);}
    return smoothstep(low,high,value);
}
// Invocation-private DAG scratch is shared by sequential coverage calls.
// A local array duplicated by FXC in the general clone path exceeds SM5 temps.
var<private> procedural_values:array<f32,32>;
fn procedural_alpha(pointer:u32,uv:vec2<f32>)->f32 {
    if !HAS_PROCEDURAL || pointer==0u {return 1.;}
    let base=pointer-1u;let header=data[base];
    for(var i=0u;i<u32(header.x);i++) {
        let node=data[base+1u+i*4u];let p=data[base+2u+i*4u];let q=data[base+3u+i*4u];
        var v=0.;
        switch u32(node.x) {
            case 0u: {v=p.x;}
            case 1u,2u: {
                let d=uv-p.xy;let local=vec2(cos(q.x)*d.x+sin(q.x)*d.y,-sin(q.x)*d.x+cos(q.x)*d.y)/p.zw;
                var distance=length(local);if node.x==2. {distance=max(abs(local.x),abs(local.y));}
                v=select(0.,1.,distance<1.);if q.y>0. {v=1.-alpha_soft_edge(1.-q.y,1.,distance);}
            }
            case 3u: {let at=dot(uv,vec2(cos(p.y),sin(p.y)))*p.x+p.z;let distance=abs(fract(at)-0.5)*2.;v=select(0.,1.,distance<p.w);if q.x>0. {v=1.-alpha_soft_edge(p.w*(1.-q.x),p.w,distance);}}
            case 4u: {
                var at=uv*p.xy;var weight=1.;var total=0.;var weights=0.;let seed=u32(q.x)+(u32(q.y)<<16u);
                for(var octave=0u;octave<u32(p.z);octave++) {total+=alpha_noise(at,seed+octave*1013u)*weight;weights+=weight;weight*=p.w;at*=2.;}
                v=total/weights;
            }
            case 5u: {v=clamp((procedural_values[u32(node.y)]-p.x)/(p.y-p.x),0.,1.);if p.z>0.5 {v=1.-v;}}
            default: {
                let a=procedural_values[u32(node.y)];let b=procedural_values[u32(node.z)];
                switch u32(node.w) {case 0u:{v=a*b;} case 1u:{v=a+b;} case 2u:{v=a-b;} case 3u:{v=min(a,b);} case 4u:{v=max(a,b);} default:{v=(a+b)*0.5;}}
            }
        }
        procedural_values[i]=clamp(v,0.,1.);
    }
    return procedural_values[u32(header.y)];
}
fn excluded_index(offset:u32,count:u32,index:u32)->bool {
    var low=0u;
    var high=count;
    loop {
        if low>=high {break;}
        let mid=low+(high-low)/2u;
        if u32(data[offset+mid].x)<index {low=mid+1u;} else {high=mid;}
    }
    if low<count {return u32(data[offset+low].x)==index;}
    return false;
}
fn protection_value(s:Stroke,uv:vec2<f32>,hit:Surface)->f32 {
    if excluded_index(s.excluded.x,s.excluded.y,hit.part) || excluded_index(s.excluded.z,s.excluded.w,hit.triangle) {return 0.;}
    var value=1.;
    if s.protection.z!=0u {
        value=0.;
        if s.protection.z!=NONE && hit.triangle!=NONE {
            var low=0u;
            var high=s.protection.z;
            loop {
                if low>=high {break;}
                let mid=low+(high-low)/2u;
                if u32(data[s.protection.y+mid].x)<hit.triangle {low=mid+1u;}
                else {high=mid;}
            }
            if low<s.protection.z {
                if u32(data[s.protection.y+low].x)==hit.triangle {value=1.;}
            }
        }
    }
    if s.protection.x!=NONE {value*=image_at(s.protection.x,uv,false,8u).r;}
    if s.protection.w!=0u {value=1.-value;}
    return clamp(value,0.,1.);
}
fn stroke_coverage(s:Stroke,uv:vec2<f32>,hit:Surface)->f32 {
    if HAS_SAMPLING && s.range.z==4u && s.source.x!=0u && data[s.source.x+1u].x==0. {return 0.;}
    var projection=projector_coverage(s,hit);
    if HAS_PROTECTION {projection*=protection_value(s,uv,hit);}
    if projection<=0. {return 0.;}
    if s.channels.y == 1u {
        let bounds = stamps[s.range.x].normal;
        if uv.x < bounds.x || uv.y < bounds.y || uv.x > bounds.z || uv.y > bounds.w { return 0.; }
        var inside = false;
        var previous = stamps[s.range.x+s.range.y-1u].point.xy;
        for (var i=0u; i<s.range.y; i++) {
            let current = stamps[s.range.x+i].point.xy;
            if (current.y > uv.y) != (previous.y > uv.y) {
                let x = current.x + (uv.y-current.y)*(previous.x-current.x)/(previous.y-current.y);
                if uv.x < x { inside = !inside; }
            }
            previous = current;
        }
        return select(0., s.config.y*s.config.z, inside)*projection;
    }
    var start=s.range.x;
    var count=s.range.y;
    if s.channels.y==2u {
        let cell=min(vec2<u32>(clamp(uv,vec2(0.),vec2(1.))*32.),vec2<u32>(31u));
        let header=uv_bins[s.channels.z+cell.y*32u+cell.x];
        start=header.x;
        count=header.y;
    }
    var coverage=0.;
    for(var i=0u;i<count;i++) {
        var index=start+i;
        if s.channels.y==2u { index=uv_bins[index].x; }
        let stamp=stamps[index];
        let pressure=stamp.dynamics.x;
        if pressure<=0. || stamp.dynamics.y<=0. {
            continue;
        }
        var local:vec2<f32>;
        if NEEDS_SURFACE && stamp.uv.w>0.5 {
            var depth_radius=0.25;
            if s.reach.w>0.5 {
                if hit.triangle==NONE { continue; }
                if s.reach.x>0.5 && hit.component!=u32(stamp.uv.z) { continue; }
                if s.reach.y > -1. && dot(hit.normal,normalize(stamp.normal.xyz))<=s.reach.y { continue; }
                depth_radius=s.reach.z;
            } else {
                if hit.triangle==NONE || hit.component!=u32(stamp.uv.z) || dot(hit.normal,normalize(stamp.normal.xyz))<=0.1 {
                    continue;
                }
            }
            let delta=hit.position-stamp.point.xyz;
            var d:vec2<f32>;
            if stamp.uv.w>1.5 {
                if abs(dot(delta,stamp.plane_depth.xyz))>stamp.plane_depth.w { continue; }
                d=vec2(dot(delta,stamp.plane_u.xyz),dot(delta,stamp.plane_v.xyz));
            } else {
            let n=normalize(stamp.normal.xyz);
            let depth=abs(dot(delta,n));
            let radius=stamp.normal.w*pressure;
            if depth>radius*depth_radius {
                continue;
            }
            let tangent=normalize(select(cross(n,vec3(0.,1.,0.)),cross(n,vec3(1.,0.,0.)),abs(n.x)<0.8));
            let bitangent=cross(n,tangent);
            d=vec2(dot(delta,tangent),dot(delta,bitangent))/radius;
            }
            let angle=stamp.uv.x;
            local=vec2(cos(angle)*d.x+sin(angle)*d.y,-sin(angle)*d.x+cos(angle)*d.y);
        }
        else {
            let d=(uv-stamp.point.xy)/(stamp.uv.xy*pressure);
            let angle=stamp.normal.x;
            local=vec2(cos(angle)*d.x+sin(angle)*d.y,-sin(angle)*d.x+cos(angle)*d.y);
        }
        let distance=length(local);
        if distance>=1. {
            continue;
        }
        let feather=1.-smoothstep(s.config.x,1.,distance);
        let alpha_uv=local*0.5+vec2(0.5);
        let alpha=image_at(s.range.w,alpha_uv,false,8u).r*procedural_alpha(s.source.w,alpha_uv);
        let amount=feather*alpha*s.config.z*stamp.dynamics.y;
        coverage=coverage+(1.-coverage)*amount;
    }
    return coverage*s.config.y*projection;
}
// Explicit bounded call stack evaluates clone sources from the immutable prefix
// before that stroke. No sample can see partially written destination pixels.
fn sampled_image(s:Stroke,uv:vec2<f32>,c:u32)->vec4<f32> {
    let base=s.source.x-1u;let low=data[base+3u+c/4u][c%4u];if low<0. {return vec4(0.);}
    let id=u32(low)+(u32(data[base+5u+c/4u][c%4u])<<16u);
    let origin=data[base];let end=data[base+1u];
    let image_uv=(uv*origin.xy-vec2(origin.z,origin.y-end.y))/vec2(end.x-origin.z,end.y-origin.w);
    return image_at(id,image_uv,false,c);
}
fn smudged_uv(s:Stroke,uv:vec2<f32>)->vec2<f32> {
    if s.source.z<2u {return uv;}
    let base=s.source.x-1u;let metrics=data[base+2u];
    let scale=metrics.yz;var distance=1e30;var arc=0.;var run=0.;var center=uv;
    for(var i=1u;i<s.source.z;i++) {
        let a=data[s.source.y+i-1u];let b=data[s.source.y+i];if a.w!=b.w {continue;}
        let delta=(b.xy-a.xy)*scale;let length2=dot(delta,delta);if length2<=1e-12 {continue;}
        let t=clamp(dot((uv-a.xy)*scale,delta)/length2,0.,1.);let point=mix(a.xy,b.xy,t);
        let d=(uv-point)*scale;let error=dot(d,d);
        if error<=distance {distance=error;arc=mix(a.z,b.z,t);run=b.w;center=point;}
    }
    if distance==1e30 {return uv;}
    let source_arc=arc*(1.-metrics.x);
    for(var i=1u;i<s.source.z;i++) {
        let a=data[s.source.y+i-1u];let b=data[s.source.y+i];
        if a.w==run && b.w==run && source_arc>=a.z && source_arc<=b.z && b.z>a.z {
            return uv+mix(a.xy,b.xy,(source_arc-a.z)/(b.z-a.z))-center;
        }
    }
    return uv;
}
fn sampled_paint(s:Stroke,uv:vec2<f32>,c:u32)->vec4<f32> {
    var value:vec4<f32>;
    if s.range.z==3u {value=sampled_image(s,uv+s.clone_data.xy,c);}
    else if s.range.z==4u {value=sampled_image(s,smudged_uv(s,uv),c);}
    else {
        let radius=data[s.source.x].zw;
        var weights=array<f32,3>(0.25,0.5,0.25);
        value=vec4(0.);
        for(var y=0u;y<3u;y++) {for(var x=0u;x<3u;x++) {
            let at=clamp(uv+vec2(f32(x)-1.,f32(y)-1.)*radius,vec2(0.),vec2(1.));
            let sample=sampled_image(s,at,c);
            value+=vec4(sample.rgb*sample.a,sample.a)*weights[x]*weights[y];
        }}
        if value.a>0. {value=vec4(value.rgb/value.a,value.a);}
    }
    if c==3u && value.a>0. {
        let normal=value.rgb*2.-vec3(1.);var canonical=vec3(0.,0.,1.);
        if dot(normal,normal)>1e-12 {canonical=normalize(normal);}
        value=vec4(canonical,value.a);
    }
    return value;
}
// Replay calls are sequential within one invocation. Sharing private frames
// avoids duplicating indexed registers when FXC inlines raw and Height passes.
var<private> clone_values:array<vec4<f32>,17>;
var<private> clone_coordinates:array<vec2<f32>,17>;
var<private> clone_indices:array<u32,17>;
var<private> clone_ends:array<u32,17>;
var<private> clone_coverages:array<f32,17>;
var<private> clone_hits:array<Surface,17>;
fn painted_general(start:u32,count:u32,uv:vec2<f32>,hit:Surface,c:u32,mask:bool,address:u32,image:u32)->vec4<f32> {
    var depth=0u;
    var current=paint_base_at(address,image,uv,c);
    clone_coordinates[0]=uv;
    clone_indices[0]=0u;
    clone_ends[0]=count;
    clone_hits[0]=hit;
    loop {
        if clone_indices[depth]>=clone_ends[depth] {
            let result=current;
            if depth==0u {
                return result;
            }
            depth--;
            var source=result;
            source.a*=clone_coverages[depth];
            current=composite(clone_values[depth],source,0u,c);
            continue;
        }
        let index=clone_indices[depth];
        clone_indices[depth]++;
        let s=strokes[start+index];
        if !mask && (s.channels.x&(1u<<c))==0u {
            continue;
        }
        let coverage=stroke_coverage(s,clone_coordinates[depth],clone_hits[depth]);
        if coverage<=0. { continue; }
        if s.range.z==1u {
            let previous=current;
            let remaining=previous.a*(1.-coverage);
            current=vec4(previous.rgb,remaining);
            if remaining<=0. { current=vec4(0.); }
            continue;
        }
        if s.range.z==2u {
            clone_values[depth]=current;
            clone_coverages[depth]=coverage;
            let source_uv=clone_coordinates[depth]+s.clone_data.xy;
            depth++;
            clone_coordinates[depth]=source_uv;
            clone_hits[depth]=surface(source_uv);
            clone_indices[depth]=0u;
            clone_ends[depth]=index;
            current=paint_base_at(address,image,source_uv,c);
            continue;
        }
        var paint=work(s.values[c],c);
        if HAS_PROJECTOR && has_projector(s) && !mask && s.range.z==0u {paint=projected_paint(s,clone_hits[depth],c,paint);}
        if HAS_SAMPLING && s.source.x!=0u && !mask {paint=sampled_paint(s,clone_coordinates[depth],c);}
        if mask {
            paint=vec4(s.values[0].rrr,1.);
        }
        paint.a*=coverage;
        current=composite(current,paint,0u,c);
    }
    return current;
}
// Clone-free replay preserves the original per-stroke arithmetic and order.
fn painted_simple(start:u32,count:u32,uv:vec2<f32>,hit:Surface,c:u32,mask:bool,address:u32,image:u32)->vec4<f32> {
    var current=paint_base_at(address,image,uv,c);
    for(var index=0u;index<count;index++) {
        let s=strokes[start+index];
        if !mask && (s.channels.x&(1u<<c))==0u { continue; }
        let coverage=stroke_coverage(s,uv,hit);
        if coverage<=0. { continue; }
        if s.range.z==1u {
            let previous=current;
            let remaining=previous.a*(1.-coverage);
            current=vec4(previous.rgb,remaining);
            if remaining<=0. { current=vec4(0.); }
            continue;
        }
        var paint=work(s.values[c],c);
        if HAS_PROJECTOR && has_projector(s) && !mask && s.range.z==0u {paint=projected_paint(s,hit,c,paint);}
        if HAS_SAMPLING && s.source.x!=0u && !mask {paint=sampled_paint(s,uv,c);}
        if mask { paint=vec4(s.values[0].rrr,1.); }
        paint.a*=coverage;
        current=composite(current,paint,0u,c);
    }
    return current;
}
fn painted(start:u32,count:u32,uv:vec2<f32>,hit:Surface,c:u32,mask:bool,address:u32,image:u32)->vec4<f32> {
    if !HAS_PAINT { return paint_base_at(address,image,uv,c); }
    if HAS_CLONE { return painted_general(start,count,uv,hit,c,mask,address,image); }
    return painted_simple(start,count,uv,hit,c,mask,address,image);
}
fn curve_value(start:u32,count:u32,value:f32)->f32 {
    for(var index=0u;index<count;index++) {
        let segment=data[start+index*2u];let tail=data[start+index*2u+1u];
        if value<=segment.x {return tail.y;}
        if value<=segment.y {
            if value==segment.y {return tail.z;}
            let t=(value-segment.x)/(segment.y-segment.x);
            return ((segment.z*t+segment.w)*t+tail.x)*t+tail.y;
        }
    }
    return data[start+(count-1u)*2u+1u].z;
}
fn hsl_value(value:vec3<f32>,adjust:vec3<f32>)->vec3<f32> {
    if all(adjust==vec3(0.,1.,0.)) {return value;}
    let rgb=clamp(value,vec3(0.),vec3(1.));
    let high=max(rgb.r,max(rgb.g,rgb.b));let low=min(rgb.r,min(rgb.g,rgb.b));
    let chroma=high-low;var l=(high+low)*0.5;var h=0.;var s=0.;
    if chroma>1e-7 {
        s=chroma/max(1.-abs(2.*l-1.),1e-7);
        if high==rgb.r {h=(rgb.g-rgb.b)/chroma;}
        else if high==rgb.g {h=(rgb.b-rgb.r)/chroma+2.;}
        else {h=(rgb.r-rgb.g)/chroma+4.;}
    }
    h=h+adjust.x;h=h-6.*floor(h/6.);
    s=clamp(s*adjust.y,0.,1.);l=clamp(l+adjust.z,0.,1.);
    let c=(1.-abs(2.*l-1.))*s;let x=c*(1.-abs(h-2.*floor(h/2.)-1.));
    var changed:vec3<f32>;
    switch u32(h) {
        case 0u: {changed=vec3(c,x,0.);} case 1u: {changed=vec3(x,c,0.);}
        case 2u: {changed=vec3(0.,c,x);} case 3u: {changed=vec3(0.,x,c);}
        case 4u: {changed=vec3(x,0.,c);} default: {changed=vec3(c,0.,x);}
    }
    return changed+vec3(l-c*0.5);
}
fn selection_value(start:u32,count:u32,triangle:u32)->f32 {
    if count==NONE || count==0u || triangle==NONE {return 0.;}
    var low=0u;var high=count;
    loop {
        if low>=high {break;}
        let mid=low+(high-low)/2u;
        if u32(data[start+mid].x)<triangle {low=mid+1u;} else {high=mid;}
    }
    if low<count {if u32(data[start+low].x)==triangle {return 1.;}}
    return 0.;
}
fn combine_mask(value:f32,source:f32,mode:u32)->f32 {
    switch mode {
        case 0u: {return source;} case 1u: {return value*source;}
        case 2u: {return value+source;} case 3u: {return value-source;}
        case 4u: {return min(value,source);} case 5u: {return max(value,source);}
        default: {return abs(value-source);}
    }
}
// Geometry data interpolate with coverage, never with absent texel RGB.
fn mesh_map_tap(offset:u32,size:vec2<i32>,coordinate:vec2<i32>)->vec4<f32> {
    let q=clamp(coordinate,vec2(0),size-vec2(1));
    let sample=data[offset+u32(q.y*size.x+q.x)];
    return vec4(sample.rgb*sample.a,sample.a);
}
fn mesh_map_at(id:u32,uv:vec2<f32>)->vec4<f32> {
    let header=data[id];let size=vec2<i32>(header.yz);
    let p=vec2(uv.x,1.-uv.y)*header.yz-vec2(0.5);
    let base=vec2<i32>(floor(p));let f=fract(p);
    // Scalar taps avoid indexable temporaries multiplied by FXC's clone inlining.
    let offset=u32(header.x)+(u32(header.w)<<16u);
    let a=mesh_map_tap(offset,size,base);
    let b=mesh_map_tap(offset,size,base+vec2(1,0));
    let c=mesh_map_tap(offset,size,base+vec2(0,1));
    let d=mesh_map_tap(offset,size,base+vec2(1,1));
    let filtered=mix(mix(a,b,f.x),mix(c,d,f.x),f.y);
    if filtered.a<=0. {return vec4(0.);}
    return vec4(filtered.rgb/filtered.a,filtered.a);
}
fn mesh_noise_hash(point:vec3<u32>,seed:u32)->f32 {
    var value=seed^(point.x*0x9e3779b9u)^(point.y*0x85ebca6bu)^(point.z*0xc2b2ae35u);
    value=value^(value>>16u);value=value*0x7feb352du;
    value=value^(value>>15u);value=value*0x846ca68bu;value=value^(value>>16u);
    return f32(value&0x00ffffffu)/16777215.;
}
fn mesh_noise(point:vec3<f32>,seed:u32)->f32 {
    let cell=vec3<u32>(floor(point));let f=fract(point);let t=f*f*(vec3(3.)-2.*f);
    var value=0.;
    for(var z=0u;z<2u;z++) {for(var y=0u;y<2u;y++) {for(var x=0u;x<2u;x++) {
        let weight=select(1.-t.x,t.x,x==1u)*select(1.-t.y,t.y,y==1u)*select(1.-t.z,t.z,z==1u);
        value+=weight*mesh_noise_hash(cell+vec3(x,y,z),seed);
    }}}
    return value;
}
fn mesh_generator(start:u32,uv:vec2<f32>)->f32 {
    let header=data[start];let roles=u32(header.y);
    if roles==0u {return 0.;}
    let first=data[start+1u];let second=data[start+2u];
    let weights=data[start+3u];let direction=data[start+4u];let settings=data[start+5u];
    var ao=vec4(0.);var curvature=vec4(0.);var normal=vec4(0.);var position=vec4(0.);var coverage=1.;
    if (roles&1u)!=0u {ao=mesh_map_at(u32(first.x)+u32(first.y)*65536u,uv);coverage=min(coverage,ao.a);}
    if (roles&2u)!=0u {curvature=mesh_map_at(u32(first.z)+u32(first.w)*65536u,uv);coverage=min(coverage,curvature.a);}
    if (roles&4u)!=0u {normal=mesh_map_at(u32(second.x)+u32(second.y)*65536u,uv);coverage=min(coverage,normal.a);}
    if (roles&8u)!=0u {position=mesh_map_at(u32(second.z)+u32(second.w)*65536u,uv);coverage=min(coverage,position.a);}
    if coverage<=0. {return 0.;}
    var value=0.;
    if u32(header.x)==0u {
        var signal=0.;var weight=0.;
        if (roles&1u)!=0u {signal+=weights.x*(1.-ao.r);weight+=weights.x;}
        if (roles&2u)!=0u {signal+=weights.y*clamp(-curvature.r*weights.z,0.,1.);weight+=weights.y;}
        value=smoothstep(header.z,header.z+header.w,signal/weight);
    } else if u32(header.x)==1u {
        value=smoothstep(header.z,header.z+header.w,clamp(curvature.r*weights.z,0.,1.));
    } else if u32(header.x)==2u {
        let normal_length=length(normal.xyz);
        if normal_length<=1e-10 {return 0.;}
        value=smoothstep(header.z,header.z+header.w,clamp(dot(normal.xyz/normal_length,direction.xyz),-1.,1.));
    } else {
        let point=position[u32(direction.w)];
        if u32(weights.w)==2u {value=smoothstep(settings.x-header.w,settings.x,point)*(1.-smoothstep(settings.y,settings.y+header.w,point));}
        else {value=smoothstep(settings.x,settings.y,point);if u32(weights.w)==1u {value=1.-value;}}
    }
    var modulation=1.;
    if settings.z>0. {
        let seed=data[start+6u];let scale=data[start+7u].xyz;
        modulation=1.-settings.z+settings.z*mesh_noise(position.xyz*scale*settings.w,u32(seed.x)+u32(seed.y)*65536u);
    }
    return clamp(value*coverage*modulation,0.,1.);
}
fn effect_value(start:u32,count:u32,value:vec3<f32>,channel:u32,uv:vec2<f32>,hit:Surface)->vec3<f32> {
    var result=value;
    for(var index=0u;index<count;index++) {
        let offset=start+index*3u;
        let header=data[offset];
        if channel!=8u && (u32(header.z)&(1u<<channel))==0u {continue;}
        let input=data[offset+1u];let output=data[offset+2u];
        let extra=u32(header.w)+u32(output.w)*65536u;
        var changed:vec3<f32>;
        if u32(header.x)==1u {
            changed=vec3(curve_value(extra,u32(input.x),result.x),curve_value(extra,u32(input.x),result.y),curve_value(extra,u32(input.x),result.z));
        } else if u32(header.x)==2u {
            changed=(result-vec3(input.y))*input.x+vec3(input.y+input.z);
        } else if u32(header.x)==3u {
            changed=hsl_value(result,input.xyz);
        } else if u32(header.x)==4u || u32(header.x)==5u || (HAS_MESH_GENERATORS && u32(header.x)==11u) {
            var source:f32;
            if u32(header.x)==4u {source=clamp(image_at(extra,uv,false,8u).r,0.,1.);}
            else if u32(header.x)==5u {source=selection_value(extra,u32(input.x),hit.triangle);}
            else {source=0.;if HAS_MESH_GENERATORS {source=mesh_generator(extra,uv);}}
            if input.z!=0. {source=1.-source;}
            changed=vec3(combine_mask(result.r,source,u32(input.y)));
        } else {
            let normalized=clamp((result-vec3(input.x))/(input.y-input.x),vec3(0.),vec3(1.));
            changed=vec3(output.x)+(output.y-output.x)*pow(normalized,vec3(input.z));
        }
        result=mix(result,changed,header.y);
        if channel==8u {result=clamp(result,vec3(0.),vec3(1.));}
    }
    return result;
}
fn mask_value(n:Node,uv:vec2<f32>,hit:Surface)->f32 {
    if HAS_SPATIAL && n.effects.y==NONE {return filtered_source(n.effects.x,uv).r;}
    var value=1.;
    if n.mask.z!=0u {
        value=0.;
        if n.mask.z!=NONE {
            var low=0u;var high=n.mask.z;
            loop {
                if low>=high {break;}
                let mid=low+(high-low)/2u;
                if u32(data[n.mask.y+mid].x)<hit.triangle {low=mid+1u;} else {high=mid;}
            }
            if low<n.mask.z {if u32(data[n.mask.y+low].x)==hit.triangle {value=1.;}}
        }
    }
    if n.mask.x!=NONE {
        value*=image_at(n.mask.x,uv,false,8u).r;
    }
    if n.strokes.w>0u {
        let paint=painted(n.strokes.z,n.strokes.w,uv,hit,0u,true,0u,NONE);
        value*=mix(1.,paint.r,paint.a);
    }
    if n.mask.w!=0u {
        value=1.-value;
    }
    if HAS_EFFECTS && (params.info.x&8u)==0u && n.effects.y>0u {value=effect_value(n.effects.x,n.effects.y,vec3(value),8u,uv,hit).r;}
    return value;
}
fn filtered_source(start:u32,uv:vec2<f32>)->vec4<f32> {
        let origin=vec2<i32>(max(vec2<i32>(params.tile.xy)-vec2(1),vec2(0)));
        let end=min(params.tile.xy+params.tile.zw+vec2(1u),params.size.xy);
        let pixel=clamp(vec2<i32>(vec2(uv.x,1.-uv.y)*vec2<f32>(params.size.xy)),origin,vec2<i32>(end)-vec2(1));
        let local=vec2<u32>(pixel-origin);
        return cached_sources[start+local.y*(end.x-u32(origin.x))+local.x];
}
fn object_tbn(n:Node,uv:vec2<f32>,hit:Surface)->mat3x3<f32> {
    let base=(n.kind.w>>1u)-1u;
    let header=data[base];
    let address=u32(header.z)+(u32(header.w)<<16u);
    let tri=triangles[hit.triangle];
    let a=tri.uvs[0].xy;
    let b=tri.uvs[1].xy-a;
    let c=tri.uvs[2].xy-a;
    let delta=uv-a;
    let det=b.x*c.y-b.y*c.x;
    let v=(delta.x*c.y-delta.y*c.x)/det;
    let w=(b.x*delta.y-b.y*delta.x)/det;
    let tangent=data[address+hit.triangle*3u]*(1.-v-w)+data[address+hit.triangle*3u+1u]*v+data[address+hit.triangle*3u+2u]*w;
    let normal=normalize(hit.normal);
    let t=normalize(tangent.xyz-normal*dot(normal,tangent.xyz));
    let bitangent=cross(normal,t)*select(1.,-1.,tangent.w<0.);
    return mat3x3(t,bitangent,normal);
}
fn object_projection_sample(n:Node,uv:vec2<f32>,hit:Surface,c:u32)->vec4<f32> {
    if hit.triangle==NONE {return vec4(0.);}
    let image=n.images[c/4u][c%4u];
    if image==NONE {return vec4(0.);}
    let base=(n.kind.w>>1u)-1u;
    let header=data[base];
    let rotation=mat3x3(data[base+1u].xyz,data[base+2u].xyz,data[base+3u].xyz);
    let local=transpose(rotation)*(hit.position-data[base+4u].xyz)*vec3(data[base+1u].w,data[base+2u].w,data[base+3u].w);
    let local_normal=transpose(rotation)*hit.normal;
    let tile_size=data[base+6u].xyz;
    var weights:vec3<f32>;
    if header.x==4. {
        weights=pow(abs(local_normal),vec3(header.y));
        weights/=max(dot(weights,vec3(1.)),1e-20);
    } else {
        // FXC cannot keep a dynamic vector-component write inside the runtime
        // layer loop. Explicit components preserve its bounded interpreter.
        weights=select(vec3(0.),vec3(1.),vec3(header.x)==vec3(1.,2.,3.));
    }
    var value=vec3(0.);
    var alpha=0.;
    for(var axis=0u;axis<3u;axis++) {
        if weights[axis]<=0. {continue;}
        let u_axis=(axis+1u)%3u;
        let v_axis=(axis+2u)%3u;
        let facing=select(1.,-1.,local_normal[axis]<0.);
        let chart=vec2(local[u_axis]*facing,local[v_axis]);
        let delta=chart-n.projection.xy;
        let angle=-n.config.w;
        var p=vec2(cos(angle)*delta.x-sin(angle)*delta.y,sin(angle)*delta.x+cos(angle)*delta.y)/n.projection.zw+vec2(0.5);
        let repeat=(n.kind.w&1u)!=0u;
        // Reduce repeat coordinates before integer image addressing. This new
        // branch does not alter legacy UV wrap/crop arithmetic.
        if repeat {p=fract(p);}
        // Filter covered source values before decoding directions or converting
        // Height. Hidden RGB in transparent Data/Normal pixels has no weight.
        var sampled=filtered_image_at(image,p,repeat,c,true);
        if sampled.a<=0. {continue;}
        if c==3u {
            let source=sampled.rgb*2.-vec3(1.);
            var detail=vec3(0.,0.,1.);
            if dot(source,source)>1e-12 {detail=normalize(source);}
            let u=rotation[u_axis]*facing;
            let v=rotation[v_axis];
            let chart_normal=rotation[axis]*facing;
            // Invert the texture-coordinate rotation, retaining tile aspect and
            // UV reflections in the corresponding normal-map axes.
            let t=normalize((u*(cos(n.config.w)*tile_size[u_axis])+v*(sin(n.config.w)*tile_size[v_axis]))*sign(n.projection.z));
            let dv=(-u*(sin(n.config.w)*tile_size[u_axis])+v*(cos(n.config.w)*tile_size[v_axis]))*sign(n.projection.w);
            let cross_b=cross(chart_normal,t);
            let b=cross_b*select(1.,-1.,dot(cross_b,dv)<0.);
            let underlying=vec3(dot(hit.normal,t),dot(hit.normal,b),dot(hit.normal,chart_normal));
            let lifted=rnm(underlying,detail);
            sampled=vec4(t*lifted.x+b*lifted.y+chart_normal*lifted.z,sampled.a);
        } else if c==4u {
            sampled=vec4((sampled.rgb-vec3(data[base+5u].y))*data[base+5u].x,sampled.a);
        }
        let coverage=weights[axis]*sampled.a;
        value+=sampled.rgb*coverage;
        alpha+=coverage;
    }
    if alpha<=0. {return vec4(0.);}
    value/=alpha;
    if c==3u {
        let tbn=object_tbn(n,uv,hit);
        if dot(value,value)>1e-12 {value=normalize(transpose(tbn)*normalize(value));}
        else {value=vec3(0.,0.,1.);}
    }
    return vec4(value,alpha);
}
fn raw_content(n:Node,uv:vec2<f32>,hit:Surface,c:u32)->vec4<f32> {
    switch n.kind.x {
        case 0u: {return work(n.values[c],c);}
        case 2u: {
            if HAS_OBJECT_PROJECTION && (n.kind.w>>1u)!=0u {return object_projection_sample(n,uv,hit,c);}
            return uv_projection_sample(n.images[c/4u][c%4u],n.projection,-n.config.w,n.kind.w!=0u,uv,c);
        }
        default: {return vec4(0.);}
    }
}
fn evaluate(uv:vec2<f32>,c:u32)->vec3<f32> {
    var hit:Surface;
    hit.triangle=NONE;
    if (params.info.x&1u)!=0u {
        hit=surface(uv);
    }
    var stack:array<vec4<f32>,17>;
    var depth=0u;
    stack[0]=vec4(initial(c),1.);
    for(var i=0u;i<params.size.w;i++) {
        let n=nodes[i];
        if n.kind.x==4u {
            depth++;
            stack[depth]=vec4(0.);
            continue;
        }
        var src:vec4<f32>;
        if n.kind.x==5u {
            src=stack[depth];
            depth--;
        }
        else {
            if (n.kind.z&(1u<<c))==0u {
                continue;
            }
            switch n.kind.x {
                case 0u: {
                    src=work(n.values[c],c);
                }
                case 1u: {
                    if (n.kind.w&1u)!=0u && c!=3u && c!=4u {
                        let pixel=vec2<u32>(vec2(uv.x,1.-uv.y)*vec2<f32>(params.size.xy));
                        let local=pixel-params.tile.xy;
                        src=cached_sources[(i*params.tile.w+local.y)*params.tile.z+local.x];
                    } else {
                        src=painted(n.strokes.x,n.strokes.y,uv,hit,c,false,n.kind.w>>1u,n.images[c/4u][c%4u]);
                    }
                }
                case 2u: {
                    if HAS_OBJECT_PROJECTION && (n.kind.w>>1u)!=0u {
                        src=object_projection_sample(n,uv,hit,c);
                    } else {
                        src=uv_projection_sample(n.images[c/4u][c%4u],n.projection,-n.config.w,n.kind.w!=0u,uv,c);
                    }
                }
                case 3u: {
                    if !color(c) {
                        continue;
                    }
                    let v=stack[depth].rgb*exp2(n.config.y);
                    let luminance=dot(v,vec3(0.2126,0.7152,0.0722));
                    src=vec4(mix(vec3(luminance),v,n.config.z),1.);
                }
                default: {
                    continue;
                }
            }
        }
        if (n.kind.z&(1u<<c))==0u {
            continue;
        }
        if HAS_SPATIAL && n.effects.w==NONE {
            // Normal evaluation also samples Height. Keep that source in a second
            // fixed tile plane rather than reading the current channel's cache.
            let extra=select(0u,66564u,c==4u && params.size.z==3u);
            src=filtered_source(n.effects.z+extra,uv);
        } else if HAS_EFFECTS && n.effects.w>0u {src=vec4(effect_value(n.effects.z,n.effects.w,src.rgb,c,uv,hit),src.a);}
        src.a*=n.config.x*mask_value(n,uv,hit);
        var mode=n.kind.y;
        if HAS_MIXING {
            mode=n.kind.y&255u;
            let mixing=n.kind.y>>8u;
            if mixing!=0u {
                let settings=data[mixing-1u+c];
                src.a*=settings.x;
                mode=u32(settings.y);
            }
        }
        let previous=stack[depth];
        var next:vec4<f32>;
        if n.kind.x==3u {
            // Adjustments change existing color and retain isolated-group coverage.
            let adjusted=composite(vec4(previous.rgb,1.),src,mode,c);
            next=vec4(adjusted.rgb,previous.a);
        }
        else {
            next=composite(previous,src,mode,c);
        }
        // Commit every composited node through the same loop-carried write.
        stack[depth]=next;
    }
    return stack[0].rgb;
}
@compute @workgroup_size(8,8) fn main(@builtin(global_invocation_id) gid:vec3<u32>) {
    if gid.x>=params.tile.z || gid.y>=params.tile.w {
        return;
    }
    let pixel=params.tile.xy+gid.xy;
    let uv=vec2((f32(pixel.x)+0.5)/f32(params.size.x),1.-(f32(pixel.y)+0.5)/f32(params.size.y));
    let c=params.size.z;
    if (params.info.x&4u)!=0u {
        let n=nodes[params.info.x>>8u];
        var hit:Surface;
        hit.triangle=NONE;
        if (params.info.x&1u)!=0u { hit=surface(uv); }
        output[gid.y*params.tile.z+gid.x]=painted(n.strokes.x,n.strokes.y,uv,hit,c,false,n.kind.w>>1u,n.images[c/4u][c%4u]);
        return;
    }
    if HAS_SPATIAL && (params.info.x&8u)!=0u {
        let n=nodes[params.info.x>>8u];
        var hit:Surface;hit.triangle=NONE;
        if (params.info.x&1u)!=0u {hit=surface(uv);}
        output[gid.y*params.tile.z+gid.x]=vec4(vec3(mask_value(n,uv,hit)),1.);
        return;
    }
    if HAS_SPATIAL && (params.info.x&16u)!=0u {
        let n=nodes[params.info.x>>8u];
        var hit:Surface;hit.triangle=NONE;
        if (params.info.x&1u)!=0u {hit=surface(uv);}
        output[gid.y*params.tile.z+gid.x]=raw_content(n,uv,hit,c);
        return;
    }
    let derives_normal=NEEDS_HEIGHT && c==3u && (params.info.x&2u)!=0u;
    var value:vec3<f32>;
    var slope:vec2<f32>;
    if HAS_PAINT_BASE && NEEDS_HEIGHT {
        // The Windows compiler inlines the whole interpreter at every call.
        // Share a call site for the four Height taps and the output channel.
        let step=1./vec2<f32>(params.size.xy);
        let low=max(vec2(0.),uv-step);
        let high=min(vec2(1.),uv+step);
        for(var tap=0u;tap<select(1u,5u,derives_normal);tap++) {
            var at=uv;
            switch tap {
                case 1u: { at.x=low.x; }
                case 2u: { at.x=high.x; }
                case 3u: { at.y=low.y; }
                case 4u: { at.y=high.y; }
                default: {}
            }
            let sampled=evaluate(at,select(4u,c,tap==0u));
            switch tap {
                case 1u: { slope.x=-sampled.r; }
                case 2u: { slope.x=(slope.x+sampled.r)/max(high.x-low.x,1e-8); }
                case 3u: { slope.y=-sampled.r; }
                case 4u: { slope.y=(slope.y+sampled.r)/max(high.y-low.y,1e-8); }
                default: { value=sampled; }
            }
        }
    } else {
        value=evaluate(uv,c);
    }
    if derives_normal {
        if !HAS_PAINT_BASE {
            let step=vec2(1./f32(params.size.x),1./f32(params.size.y));
            let low=max(vec2(0.),uv-step);
            let high=min(vec2(1.),uv+step);
            slope.x=(evaluate(vec2(high.x,uv.y),4u).r-evaluate(vec2(low.x,uv.y),4u).r)/max(high.x-low.x,1e-8);
            slope.y=(evaluate(vec2(uv.x,high.y),4u).r-evaluate(vec2(uv.x,low.y),4u).r)/max(high.y-low.y,1e-8);
        }
        let dhdu=slope.x;
        let dhdv=slope.y;
        let hit=surface(uv);
        if hit.triangle==NONE {
            // Empty atlas space has no physical metric. Preserve authored normals.
            output[gid.y*params.tile.z+gid.x]=vec4(normalize(value)*0.5+vec3(0.5),1.);
            return;
        }
        if HAS_OBJECT_PROJECTION && (params.info.x&32u)!=0u {
            var frame:mat3x3<f32>;
            for(var i=0u;i<params.size.w;i++) {
                let n=nodes[i];
                if n.kind.x==2u && (n.kind.w>>1u)!=0u {frame=object_tbn(n,uv,hit);break;}
            }
            let a=dot(hit.du,frame[0]); let b=dot(hit.dv,frame[0]);
            let c_metric=dot(hit.du,frame[1]); let d=dot(hit.dv,frame[1]);
            let det=a*d-b*c_metric;
            if abs(det)>1e-12 {
                let gx=(dhdu*d-dhdv*c_metric)/det;
                let gy=(dhdv*a-dhdu*b)/det;
                value=rnm(normalize(value),normalize(vec3(-gx,-gy,1.)))*0.5+vec3(0.5);
            } else {value=normalize(value)*0.5+vec3(0.5);}
        } else {
        let tangent=normalize(hit.du);
        let normal=normalize(cross(hit.du,hit.dv));
        let bitangent=normalize(cross(normal,tangent));
        let a=length(hit.du);
        let b=dot(hit.dv,tangent);
        let d=dot(hit.dv,bitangent);
        let gx=dhdu/max(a,1e-8);
        let gy=(dhdv-b*gx)/max(abs(d),1e-8)*sign(d);
        let relief=normalize(vec3(-gx,-gy,1.));
        value=rnm(normalize(value),relief)*0.5+vec3(0.5);
        }
    }
    else if c==3u {
        value=normalize(value)*0.5+vec3(0.5);
    }
    else if color(c) {
        value=encode(value);
    }
    else if c!=4u {
        value=vec3(value.r);
    }
    output[gid.y*params.tile.z+gid.x]=vec4(value,1.);
}

// Tile-local ordered filters. The host supplies the sum of all spatial supports
// as a halo and copies only the valid inner result into composition scratch.
fn filter_tap(pixel:vec2<i32>)->vec4<f32> {
    let at=clamp(pixel,vec2(0),vec2<i32>(params.tile.zw)-vec2(1));
    return cached_sources[u32(at.y)*params.tile.z+u32(at.x)];
}
fn premultiply(value:vec4<f32>)->vec4<f32> {return vec4(value.rgb*value.a,value.a);}
fn unpremultiply(value:vec4<f32>)->vec4<f32> {
    if value.a<=1e-8 {return vec4(0.);}
    return vec4(value.rgb/value.a,value.a);
}
fn mix_coverage(a:vec4<f32>,b:vec4<f32>,strength:f32)->vec4<f32> {
    return unpremultiply(mix(premultiply(a),premultiply(b),strength));
}
fn filter_linear(pixel:vec2<f32>)->vec4<f32> {
    let base=vec2<i32>(floor(pixel));let f=fract(pixel);
    return unpremultiply(mix(mix(premultiply(filter_tap(base)),premultiply(filter_tap(base+vec2(1,0))),f.x),mix(premultiply(filter_tap(base+vec2(0,1))),premultiply(filter_tap(base+vec2(1,1))),f.x),f.y));
}
@compute @workgroup_size(8,8) fn effect_stage(@builtin(global_invocation_id) gid:vec3<u32>) {
    if gid.x>=params.tile.z || gid.y>=params.tile.w {return;}
    let node=nodes[(params.info.x>>8u)&65535u];let mask=params.size.z==8u;
    let descriptor=select(node.effects.z,node.effects.x,mask)+(params.info.x>>24u)*3u;
    let header=data[descriptor];let controls=data[descriptor+1u];let tail=data[descriptor+2u];
    let position=gid.y*params.tile.z+gid.x;let centre=cached_sources[position];let kind=u32(header.x);
    if !mask && (u32(header.z)&(1u<<params.size.z))==0u {output[position]=centre;return;}
    let uv=vec2((f32(params.tile.x+gid.x)+0.5)/f32(params.size.x),1.-(f32(params.tile.y+gid.y)+0.5)/f32(params.size.y));
    if kind==10u {
        let image=u32(header.w)+u32(tail.w)*65536u;var displacement:vec2<f32>;
        if image!=NONE {displacement=clamp(image_at(image,uv,false,8u).rg,vec2(0.),vec2(1.))*2.-vec2(1.);}
        else {
            let seed=u32(tail.x)+(u32(tail.y)<<16u);
            displacement=vec2(alpha_noise(uv*controls.z,seed),alpha_noise(uv*controls.z,seed^0x9e3779b9u))*2.-vec2(1.);
        }
        let changed=filter_linear(vec2<f32>(gid.xy)+displacement*controls.xy*vec2<f32>(params.size.xy)*vec2(1.,-1.));
        output[position]=mix_coverage(centre,changed,header.y);return;
    }
    if kind>=6u && kind<=9u {
        let vertical=(params.info.x&64u)!=0u;
        let radius=i32(ceil(select(controls.x*f32(params.size.x),controls.y*f32(params.size.y),vertical)));
        var value=vec4(0.);if kind==8u {value=vec4(1.);}
        for(var step=-radius;step<=radius;step++) {
            var at=vec2<i32>(gid.xy);if vertical {at.y+=step;} else {at.x+=step;}
            var tap=filter_tap(at);
            if kind==6u || kind==9u {if !vertical {tap=premultiply(tap);} value+=tap;}
            else if kind==7u {value=max(value,tap);} else {value=min(value,tap);}
        }
        if kind==6u || kind==9u {value/=f32(2*radius+1);}
        if vertical {
            let original=cached_sources[params.tile.z*params.tile.w+position];
            if kind==6u {value=mix_coverage(original,unpremultiply(value),header.y);}
            else if kind==9u {value=vec4(original.rgb+(original.rgb-unpremultiply(value).rgb)*controls.z*header.y,original.a);}
            else {value=mix(original,value,header.y);}
            if mask {value=vec4(clamp(value.rgb,vec3(0.),vec3(1.)),1.);}
        }
        output[position]=value;
    } else {
        var hit:Surface;hit.triangle=NONE;if (params.info.x&1u)!=0u {hit=surface(uv);}
        output[position]=vec4(effect_value(descriptor,1u,centre.rgb,params.size.z,uv,hit),centre.a);
    }
}




