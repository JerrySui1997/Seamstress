struct Node  {
    values:array<vec4<f32>,8>,kind:vec4<u32>,config:vec4<f32>,projection:vec4<f32>,images:array<vec4<u32>,2>,mask:vec4<u32>,strokes:vec4<u32>
}
struct Stroke  {
    values:array<vec4<f32>,8>,range:vec4<u32>,config:vec4<f32>,clone_data:vec4<f32>,channels:vec4<u32>
}
struct Stamp  {
    point:vec4<f32>,normal:vec4<f32>,uv:vec4<f32>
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
fn image_at(id:u32,uv:vec2<f32>,repeat:bool,c:u32)->vec4<f32> {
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
        if color(c) {
            samples[i]=vec4(samples[i].rgb*samples[i].a,samples[i].a);
        }
    }
    let filtered=mix(mix(samples[0],samples[1],f.x),mix(samples[2],samples[3],f.x),f.y);
    if color(c) {
        if filtered.a<=0. { return vec4(0.); }
        return vec4(filtered.rgb/filtered.a,filtered.a);
    }
    return filtered;
}
struct Surface  {
    position:vec3<f32>,normal:vec3<f32>,triangle:u32,component:u32,du:vec3<f32>,dv:vec3<f32>
}
fn surface(uv:vec2<f32>)->Surface {
    var hit:Surface;
    hit.triangle=NONE;
    hit.component=NONE;
    hit.normal=vec3(0.,0.,1.);
    hit.du=vec3(1.,0.,0.);
    hit.dv=vec3(0.,1.,0.);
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
    if c==3u {
        value=rnm(normalize(dst.rgb),normalize(src.rgb));
    }
    let rgb=(src.rgb*src.a*(1.-dst.a)+value*src.a*dst.a+dst.rgb*dst.a*(1.-src.a))/alpha;
    return vec4(rgb,alpha);
}
fn stroke_coverage(s:Stroke,uv:vec2<f32>,hit:Surface)->f32 {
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
        return select(0., s.config.y*s.config.z, inside);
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
        let pressure=stamp.point.w;
        if pressure<=0. {
            continue;
        }
        var local:vec2<f32>;
        if stamp.uv.w>0.5 {
            if hit.triangle==NONE || hit.component!=u32(stamp.uv.z) || dot(hit.normal,normalize(stamp.normal.xyz))<=0.1 {
                continue;
            }
            let delta=hit.position-stamp.point.xyz;
            let n=normalize(stamp.normal.xyz);
            let depth=abs(dot(delta,n));
            let radius=stamp.normal.w*pressure;
            if depth>radius*0.25 {
                continue;
            }
            let tangent=normalize(select(cross(n,vec3(0.,1.,0.)),cross(n,vec3(1.,0.,0.)),abs(n.x)<0.8));
            let bitangent=cross(n,tangent);
            let d=vec2(dot(delta,tangent),dot(delta,bitangent))/radius;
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
        let alpha=image_at(s.range.w,local*0.5+vec2(0.5),false,8u).r;
        let amount=feather*alpha*s.config.z*pressure;
        coverage=coverage+(1.-coverage)*amount;
    }
    return coverage*s.config.y;
}
// Explicit bounded call stack evaluates clone sources from the immutable prefix
// before that stroke. No sample can see partially written destination pixels.
fn painted(start:u32,count:u32,uv:vec2<f32>,hit:Surface,c:u32,mask:bool)->vec4<f32> {
    var values:array<vec4<f32>,17>;
    var coordinates:array<vec2<f32>,17>;
    var indices:array<u32,17>;
    var ends:array<u32,17>;
    var coverages:array<f32,17>;
    var hits:array<Surface,17>;
    var depth=0u;
    var current=vec4(0.);
    coordinates[0]=uv;
    indices[0]=0u;
    ends[0]=count;
    hits[0]=hit;
    loop {
        if indices[depth]>=ends[depth] {
            let result=current;
            if depth==0u {
                return result;
            }
            depth--;
            var source=result;
            source.a*=coverages[depth];
            current=composite(values[depth],source,0u,c);
            continue;
        }
        let index=indices[depth];
        indices[depth]++;
        let s=strokes[start+index];
        if !mask && (s.channels.x&(1u<<c))==0u {
            continue;
        }
        let coverage=stroke_coverage(s,coordinates[depth],hits[depth]);
        if coverage<=0. { continue; }
        if s.range.z==1u {
            let previous=current;
            let remaining=previous.a*(1.-coverage);
            current=vec4(previous.rgb,remaining);
            if remaining<=0. { current=vec4(0.); }
            continue;
        }
        if s.range.z==2u {
            values[depth]=current;
            coverages[depth]=coverage;
            let source_uv=coordinates[depth]+s.clone_data.xy;
            depth++;
            coordinates[depth]=source_uv;
            hits[depth]=surface(source_uv);
            indices[depth]=0u;
            ends[depth]=index;
            current=vec4(0.);
            continue;
        }
        var paint=work(s.values[c],c);
        if mask {
            paint=vec4(s.values[0].rrr,1.);
        }
        paint.a*=coverage;
        current=composite(current,paint,0u,c);
    }
    return current;
}
fn mask_value(n:Node,uv:vec2<f32>,hit:Surface)->f32 {
    var value=1.;
    if n.mask.z!=0u {
        value=0.;
        if n.mask.z!=NONE {
            // Compiled selection indices are sorted; authored ordering is unchanged.
            var low=0u;
            var high=n.mask.z;
            loop {
                if low>=high { break; }
                let mid=low+(high-low)/2u;
                if u32(data[n.mask.y+mid].x)<hit.triangle { low=mid+1u; }
                else { high=mid; }
            }
            if low<n.mask.z {
                if u32(data[n.mask.y+low].x)==hit.triangle { value=1.; }
            }
        }
    }
    if n.mask.x!=NONE {
        value*=image_at(n.mask.x,uv,false,8u).r;
    }
    if n.strokes.w>0u {
        let paint=painted(n.strokes.z,n.strokes.w,uv,hit,0u,true);
        value*=mix(1.,paint.r,paint.a);
    }
    if n.mask.w!=0u {
        value=1.-value;
    }
    return value;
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
                    src=painted(n.strokes.x,n.strokes.y,uv,hit,c,false);
                }
                case 2u: {
                    let delta=uv-vec2(0.5)-n.projection.xy;
                    let angle=-n.config.w;
                    let p=vec2(cos(angle)*delta.x-sin(angle)*delta.y,sin(angle)*delta.x+cos(angle)*delta.y)/n.projection.zw+vec2(0.5);
                    let image=n.images[c/4u][c%4u];
                    if image==NONE {
                        continue;
                    }
                    src=image_at(image,p,n.kind.w!=0u,c);
                    if c==3u {
                        if src.a<=0. { continue; }
                        src=vec4(normalize(src.rgb*2.-vec3(1.)),src.a);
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
        src.a*=n.config.x*mask_value(n,uv,hit);
        let previous=stack[depth];
        var next:vec4<f32>;
        if n.kind.x==3u {
            // Adjustments change existing color and retain isolated-group coverage.
            let adjusted=composite(vec4(previous.rgb,1.),src,n.kind.y,c);
            next=vec4(adjusted.rgb,previous.a);
        }
        else {
            next=composite(previous,src,n.kind.y,c);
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
    var value=evaluate(uv,c);
    if c==3u && (params.info.x&2u)!=0u {
        let step=vec2(1./f32(params.size.x),1./f32(params.size.y));
        let low=max(vec2(0.),uv-step);
        let high=min(vec2(1.),uv+step);
        let dhdu=(evaluate(vec2(high.x,uv.y),4u).r-evaluate(vec2(low.x,uv.y),4u).r)/max(high.x-low.x,1e-8);
        let dhdv=(evaluate(vec2(uv.x,high.y),4u).r-evaluate(vec2(uv.x,low.y),4u).r)/max(high.y-low.y,1e-8);
        let hit=surface(uv);
        if hit.triangle==NONE {
            // Empty atlas space has no physical metric. Preserve authored normals.
            output[gid.y*params.tile.z+gid.x]=vec4(normalize(value)*0.5+vec3(0.5),1.);
            return;
        }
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




