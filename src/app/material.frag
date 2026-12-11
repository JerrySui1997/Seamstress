#version 330 core
in vec2 screen;
out vec4 colour;
uniform sampler2D maps[6];
uniform int has_map[5];
uniform float aspect,yaw,pitch,distance,tiling,light_angle,exposure,roughness,metallic,normal_strength,height_strength,displacement_scale;
uniform int shape,unlit,lighting,clay;
uniform vec2 pan;
const float PI=3.14159265;
vec3 toLinear(vec3 c){return mix(c/12.92,pow((c+0.055)/1.055,vec3(2.4)),step(vec3(0.04045),c));}
vec3 toSrgb(vec3 c){return mix(c*12.92,1.055*pow(max(c,vec3(0)),vec3(1.0/2.4))-0.055,step(vec3(0.0031308),c));}
vec3 brdf(vec3 n,vec3 v,vec3 l,vec3 base,float r,float m){
    vec3 h=normalize(v+l);float nl=max(dot(n,l),0.0),nv=max(dot(n,v),0.001),nh=max(dot(n,h),0.0),vh=max(dot(v,h),0.0);
    float a=r*r,aa=a*a,d=nh*nh*(aa-1.0)+1.0;float D=aa/(PI*d*d+0.0001);
    float k=(r+1.0)*(r+1.0)/8.0;float G=nv/(nv*(1.0-k)+k)*nl/(nl*(1.0-k)+k);
    vec3 F=mix(vec3(0.04),base,m)+(1.0-mix(vec3(0.04),base,m))*pow(1.0-vh,5.0);
    return ((1.0-F)*(1.0-m)*base/PI+F*D*G/(4.0*nv*nl+0.001))*nl;
}
void main(){
    vec3 forward=vec3(sin(yaw)*cos(pitch),sin(pitch),cos(yaw)*cos(pitch));
    vec3 right=normalize(cross(vec3(0,1,0),forward)),up=cross(forward,right);
    vec3 ro=forward*distance-right*pan.x-up*pan.y;
    vec3 rd=normalize(-forward+screen.x*aspect*0.44*right+screen.y*0.44*up);
    float t=-1.0;vec3 n=vec3(0,0,1),T=vec3(1,0,0),B=vec3(0,1,0);vec2 uv;
    if(shape==0){float b=dot(ro,rd),c=dot(ro,ro)-1.0,d=b*b-c;if(d>=0.0){t=-b-sqrt(d);vec3 p=ro+rd*t;n=normalize(p);uv=vec2(0.5-atan(p.z,p.x)/(2.0*PI),acos(clamp(p.y,-1.0,1.0))/PI);T=normalize(vec3(p.z,0,-p.x)+vec3(0.00001,0,0));B=cross(n,T);}}
    else if(shape==1){if(abs(rd.z)>0.0001){t=-ro.z/rd.z;vec3 p=ro+rd*t;if(max(abs(p.x),abs(p.y))>1.15)t=-1.0;uv=vec2(p.x/2.3+0.5,0.5-p.y/2.3);n=vec3(0,0,rd.z<0.0?1.0:-1.0);T=vec3(1,0,0);B=vec3(0,1,0);}}
    else if(shape==3){
        // Resolution-independent bound: 128 heightfield samples and 8 bisections.
        float extent=max(displacement_scale,0.00001);
        vec2 dimensions=vec2(textureSize(maps[4],0));
        float imageAspect=dimensions.y/max(dimensions.x,1.0);
        vec3 inverseRay=1.0/mix(vec3(0.000001),rd,greaterThan(abs(rd),vec3(0.000001)));
        vec3 bounds=vec3(1.15,1.15*imageAspect,extent);
        vec3 slabA=(-bounds-ro)*inverseRay,slabB=(bounds-ro)*inverseRay;
        vec3 enter=min(slabA,slabB),leave=max(slabA,slabB);
        float nearT=max(max(max(enter.x,enter.y),enter.z),0.0);
        float farT=min(min(leave.x,leave.y),leave.z);
        if(farT>nearT){
            float previous=nearT;vec3 p=ro+rd*previous;
            vec2 q=vec2(p.x/2.3+0.5,0.5-p.y/(2.3*imageAspect))*tiling;
            float old=p.z-(textureLod(maps[4],q,0.0).r-0.5)*displacement_scale;
            for(int step=1;step<=128;step++){
                float candidate=mix(nearT,farT,float(step)/128.0);p=ro+rd*candidate;
                q=vec2(p.x/2.3+0.5,0.5-p.y/(2.3*imageAspect))*tiling;
                float value=p.z-(textureLod(maps[4],q,0.0).r-0.5)*displacement_scale;
                if(old*value<=0.0){
                    float a=previous,b=candidate;
                    for(int refine=0;refine<8;refine++){
                        float mid=(a+b)*0.5;vec3 hit=ro+rd*mid;
                        vec2 huv=vec2(hit.x/2.3+0.5,0.5-hit.y/(2.3*imageAspect))*tiling;
                        float f=hit.z-(textureLod(maps[4],huv,0.0).r-0.5)*displacement_scale;
                        if(f*old>0.0)a=mid;else b=mid;
                    }
                    t=(a+b)*0.5;p=ro+rd*t;
                    if(abs(p.x)>1.15||abs(p.y)>1.15*imageAspect)t=-1.0;
                    uv=vec2(p.x/2.3+0.5,0.5-p.y/(2.3*imageAspect));break;
                }
                old=value;previous=candidate;
            }
        }
    }
    else{vec3 inv=1.0/rd;vec3 a=(-vec3(0.78)-ro)*inv,b=(vec3(0.78)-ro)*inv;vec3 lo=min(a,b),hi=max(a,b);t=max(max(lo.x,lo.y),lo.z);if(t>min(min(hi.x,hi.y),hi.z))t=-1.0;vec3 p=ro+rd*t;vec3 q=abs(p);if(q.x>q.y&&q.x>q.z){n=vec3(sign(p.x),0,0);T=vec3(0,0,-sign(p.x));B=vec3(0,1,0);}else if(q.y>q.z){n=vec3(0,sign(p.y),0);T=vec3(1,0,0);B=vec3(0,0,-sign(p.y));}else{n=vec3(0,0,sign(p.z));T=vec3(sign(p.z),0,0);B=vec3(0,1,0);}uv=vec2(dot(p,T),-dot(p,B))/1.56+0.5;}
    vec3 bg=mix(vec3(0.065,0.077,0.097),vec3(0.12,0.139,0.163),screen.y*0.5+0.5);
    bg*=1.0-0.15*length(screen*vec2(aspect,1));
    if(t<=0.0){colour=vec4(bg,1);return;}
    uv*=tiling;
    vec3 base=texture(maps[0],uv).rgb;float alpha=texture(maps[0],uv).a;
    if(clay==1){base=vec3(0.46);alpha=1.0;}
    if(unlit==1){colour=vec4(mix(bg,toSrgb(base),alpha),1);return;}
    float r=has_map[1]==1?texture(maps[2],uv).r:roughness;
    float m=has_map[2]==1?texture(maps[3],uv).r:metallic;r=clamp(r,0.04,1.0);
    vec3 local=vec3(0,0,1);
    if(has_map[0]==1){local=texture(maps[1],uv).xyz*2.0-1.0;local.xy*=normal_strength;local=normalize(local);}
    if(has_map[3]==1&&height_strength>0.0){vec2 px=1.0/vec2(textureSize(maps[4],0));float dx=(texture(maps[4],uv+vec2(px.x,0)).r-texture(maps[4],uv-vec2(px.x,0)).r)/(2.0*px.x);float dy=(texture(maps[4],uv+vec2(0,px.y)).r-texture(maps[4],uv-vec2(0,px.y)).r)/(2.0*px.y);local=normalize(local+vec3(-dx,dy,0)*height_strength);}
    n=normalize(T*local.x+B*local.y+n*local.z);
    vec3 v=-rd,l=normalize(vec3(sin(light_angle)*1.5,1.4,cos(light_angle)*1.5));
    vec3 warm=lighting==1?vec3(1.1,1.05,0.94):vec3(1.0,0.96,0.90);
    if(lighting==2)l=normalize(vec3(sin(light_angle)*2.0,0.25,cos(light_angle)*2.0));
    float ao=has_map[4]==1?texture(maps[5],uv).r:1.0;
    vec3 ambient=mix(vec3(0.16,0.20,0.27),vec3(0.38,0.42,0.47),n.y*0.5+0.5);
    vec3 result=base*ambient*(1.0-m)*ao;
    result+=brdf(n,v,l,base,r,m)*warm*3.0;
    result+=brdf(n,v,normalize(vec3(-l.z,0.6,-l.x)),base,r,m)*vec3(0.65,0.77,1.0)*0.85;
    // Broad studio reflection supplies a readable roughness cue without a baked HDR image.
    vec3 refl=reflect(-v,n);float broad=pow(max(dot(refl,l),0.0),mix(120.0,1.5,r));
    result+=mix(vec3(0.04),base,m)*broad*(1.0-r*0.65)*ao;
    result*=exp2(exposure);result=result/(vec3(1)+result*0.35);
    colour=vec4(mix(bg,toSrgb(result),alpha),1);
}
