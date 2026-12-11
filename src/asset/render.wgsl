struct Params {
    matrix:mat4x4<f32>, view:mat4x4<f32>, eye:vec4<f32>, light:vec4<f32>, color:vec4<f32>, config:vec4<f32>, output:vec4<f32>
}
@group(0) @binding(0) var<uniform> p:Params;
@group(0) @binding(1) var base:texture_2d<f32>;
@group(0) @binding(2) var rough:texture_2d<f32>;
@group(0) @binding(3) var metal:texture_2d<f32>;
@group(0) @binding(4) var normal:texture_2d<f32>;
@group(0) @binding(5) var height:texture_2d<f32>;
@group(0) @binding(6) var ao:texture_2d<f32>;
@group(0) @binding(7) var emission:texture_2d<f32>;
@group(0) @binding(8) var opacity:texture_2d<f32>;
@group(0) @binding(9) var smp:sampler;
@group(0) @binding(10) var<storage,read> visibility:array<u32>;
@group(0) @binding(11) var<storage,read> polygroup_colors:array<u32>;
struct Out {
    @builtin(position) clip:vec4<f32>, @location(0) world:vec3<f32>, @location(1) normal:vec3<f32>, @location(2) tangent:vec4<f32>, @location(3) uv:vec2<f32>, @location(4) @interpolate(flat) part:u32, @location(5) @interpolate(flat) triangle:u32
}
@vertex fn vs_main(@location(0) position:vec3<f32>,@location(1) n:vec3<f32>,@location(2) t:vec4<f32>,@location(3) uv:vec2<f32>,@location(4) part:u32,@location(5) triangle:u32)->Out {
    return Out(p.matrix*vec4(position,1.),position,n,t,uv,part,triangle);
}
fn srgb(c:vec3<f32>)->vec3<f32> {
    return select(1.055*pow(max(c,vec3(0.)),vec3(1./2.4))-vec3(0.055),12.92*c,c<=vec3(0.0031308));
}
fn linear(c:vec3<f32>)->vec3<f32> {
    return select(pow((c+vec3(0.055))/1.055,vec3(2.4)),c/12.92,c<=vec3(0.04045));
}
// Opposing normal-map texels can average to zero at a mip level.
fn safe_normalize(value:vec3<f32>, fallback:vec3<f32>)->vec3<f32> {
    let magnitude=dot(value,value);
    if magnitude<1e-12 { return fallback; }
    return value*inverseSqrt(magnitude);
}
fn hidden_index(offset:u32,count:u32,index:u32)->bool {
    var low=0u;
    var high=count;
    loop {
        if low>=high {break;}
        let mid=low+(high-low)/2u;
        if visibility[offset+mid]<index {low=mid+1u;} else {high=mid;}
    }
    if low<count {return visibility[offset+low]==index;}
    return false;
}
@fragment fn fs_main(i:Out,@builtin(front_facing) front:bool)->@location(0) vec4<f32> {
    if hidden_index(2u,visibility[0],i.part) || hidden_index(2u+visibility[0],visibility[1],i.triangle) {discard;}
    let mode=u32(p.config.y);
    if mode==6u {
        let color=polygroup_colors[i.triangle];
        let rgb=vec3<f32>(f32(color&255u),f32((color>>8u)&255u),f32((color>>16u)&255u))/255.;
        return vec4(linear(rgb),1.);
    }
    let uv=vec2(i.uv.x,1.-i.uv.y);
    let b=textureSample(base,smp,uv).rgb;
    let r=clamp(textureSample(rough,smp,uv).r,0.045,1.);
    let m=clamp(textureSample(metal,smp,uv).r,0.,1.);
    let nm=safe_normalize(textureSample(normal,smp,uv).rgb*2.-vec3(1.),vec3(0.,0.,1.));
    let h=textureSample(height,smp,uv).r;
    let occ=textureSample(ao,smp,uv).r;
    let e=textureSample(emission,smp,uv).rgb;
    let alpha=textureSample(opacity,smp,uv).r;
    if alpha<=1./255. {
        discard;
    }
    var n=normalize(i.normal);
    let t=normalize(i.tangent.xyz-n*dot(n,i.tangent.xyz));
    let bitangent=cross(n,t)*i.tangent.w;
    n=normalize(t*nm.x+bitangent*nm.y+n*nm.z);
    if !front {
        n = -n;
    }
    var c=b;
    var inspection=false;
    if mode==0u {
        let l=normalize(p.light.xyz);
        let v=normalize(p.eye.xyz-i.world);
        let hv=safe_normalize(l+v,n);
        let ndl=max(dot(n,l),0.);
        let ndv=max(dot(n,v),0.001);
        let ndh=max(dot(n,hv),0.);
        let vdh=max(dot(v,hv),0.);
        let a=r*r;
        let a2=a*a;
        let denom=ndh*ndh*(a2-1.)+1.;
        let distribution=a2/(3.14159265*denom*denom);
        let k=(r+1.)*(r+1.)/8.;
        let geometry=ndv/(ndv*(1.-k)+k)*ndl/(ndl*(1.-k)+k);
        let f0=mix(vec3(0.04),b,m);
        let fresnel=f0+(vec3(1.)-f0)*pow(1.-vdh,5.);
        let spec=distribution*geometry*fresnel/max(4.*ndv*ndl,0.001);
        let diffuse=(vec3(1.)-fresnel)*(1.-m)*b/3.14159265;
        c=(diffuse+spec)*p.light.w*p.color.rgb*ndl+b*(1.-m)*occ*p.color.a+f0*occ*p.color.a*0.25+e;
        c=c*exp2(p.config.x);
        c=c/(vec3(1.)+c);
    }
    else if mode==2u {
        let id=i.part+1u;
        c=vec3(f32(id&255u),f32((id>>8u)&255u),f32((id>>16u)&255u))/255.;
        inspection=true;
    }
    else if mode==3u {
        c=n*0.5+vec3(0.5);
        inspection=true;
    }
    else if mode==4u {
        let distance=-(p.view*vec4(i.world,1.)).z;
        c=vec3(clamp((distance-p.config.z)/(p.config.w-p.config.z),0.,1.));
        inspection=true;
    }
    else if mode==5u {
        c=vec3(i.uv,0.);
        inspection=true;
    }
    else if mode>=10u {
        inspection=true;
        switch mode {
            case 10u: {
                c=srgb(b);
            }
            case 11u: {
                c=vec3(textureSample(rough,smp,uv).r);
            }
            case 12u: {
                c=vec3(m);
            }
            case 13u: {
                c=nm*0.5+vec3(0.5);
            }
            case 14u: {
                c=vec3(h*0.5+0.5);
            }
            case 15u: {
                c=vec3(occ);
            }
            case 16u: {
                c=srgb(e);
            }
            default: {
                c=vec3(alpha);
            }
        }
    }
    if inspection {
        c=clamp(c,vec3(0.),vec3(1.));
        if p.output.x>0.5 {
            c=linear(c);
        }
    }
    else if p.output.x<0.5 {
        c=srgb(c);
    }
    return vec4(c,select(1.,clamp(alpha,0.,1.),mode<=1u));
}
