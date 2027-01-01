// Images are written in display space, as required by egui's unorm sampler.
// Local axes are X forward, Y port, Z up. The synthetic cameras use the
// exact same face basis as analysis. A camera sees the rig except itself.
struct Cam {
 eye:vec4f, // w: 0 offline, 1 surround, 2 main
 dir:vec4f, // w: angular lens
 right:vec4f, up:vec4f, // w: horizontal/vertical half extent
 lens:vec4f,k:vec4f,gain:vec4f,  // normalized principal point and radial coefficients
}
struct Lamp { p:vec4f,dir:vec4f }
struct Frame {
 rig:mat4x4f, inv:mat4x4f,
 env:vec4f, // t range ambient lamp power
 flags:vec4f, // number of sensors, lights, particles, selected object
 stitch:vec4f, // mode, radius, sources, roll of panorama
 size:vec4f, // body dimensions, mark selection
 tune:vec4f,
 cam:array<Cam,35>, lamps:array<Lamp,32>,
}
@group(0) @binding(0) var<uniform> f:Frame;
@group(1) @binding(0) var raw:texture_2d_array<f32>;
@group(1) @binding(1) var samp:sampler;
@group(1) @binding(2) var depth_map:texture_depth_2d_array;
const PI=3.14159265;
const EXTERNAL=32u;
const EDIT=33u;
const FUSION=34u;
struct Out{
 @builtin(position) pos:vec4f,
 @location(0) world:vec3f,
 @location(1) n:vec3f,
 @location(2) c:vec3f,
 @location(3) @interpolate(flat) tags:vec4f,
}
struct Screen{
 @builtin(position) pos:vec4f,
 @location(0) uv:vec2f,
 @location(1) @interpolate(flat) view:u32,
}
@vertex fn fullscreen(@builtin(vertex_index) i:u32, @builtin(instance_index) idx:u32)->Screen{
 var o:Screen;
 o.uv=vec2f(f32((i<<1u)&2u),f32(i&2u));
 o.pos=vec4f(o.uv*2.-1.,1.,1.);
 o.view=idx;
 return o;
}
fn ray(c:Cam,uv:vec2f)->vec3f{
 let p=uv*2.-1.;
 return normalize(c.dir.xyz+c.right.xyz*p.x*c.right.w+c.up.xyz*p.y*c.up.w);
}
fn lens(inst:u32)->Cam{
 let id=inst%64u; let face=inst/128u;
 let c=f.cam[id];
 if face==0u{return c;}
 var a=c.dir.xyz;var r=c.right.xyz;var u=c.up.xyz;
 if face==2u{a=c.right.xyz;r=-c.dir.xyz;}
 if face==3u{a=-c.right.xyz;r=c.dir.xyz;}
 if face==4u{a=c.up.xyz;u=-c.dir.xyz;}
 if face==5u{a=-c.up.xyz;u=c.dir.xyz;}
 return Cam(c.eye,vec4f(a,0.),vec4f(r,1.),vec4f(u,1.),c.lens,c.k,c.gain);
}
fn radial(c:Cam,angle:f32)->f32{
 let t=angle*angle;
 return angle*(1.+t*(c.k.x+t*(c.k.y+t*(c.k.z+t*c.k.w))));
}
fn inverse_radial(c:Cam,r:f32)->f32{
 if c.dir.w>2.5{return atan(r);}
 if c.dir.w<1.5{return r;}
 var lo=0.;var hi=PI*.5;
 for(var j=0;j<18;j++){
  let mid=.5*(hi+lo);
  if radial(c,mid)<r {lo=mid;}else{hi=mid;}
 }
 return .5*(hi+lo);
}
fn hash(p:vec2f)->f32{
 var q=fract(vec3f(p.xyx)*vec3f(.1031,.103,.0973));
 q+=dot(q,q.yzx+33.33);
 return fract((q.x+q.y)*q.z);
}
fn noise(p:vec2f)->f32{
 let q=floor(p);let u=fract(p);let w=u*u*(3.-2.*u);
 return mix(mix(hash(q),hash(q+vec2f(1,0)),w.x),mix(hash(q+vec2f(0,1)),hash(q+vec2f(1,1)),w.x),w.y);
}
fn water(d:vec3f)->vec3f{
 let up=clamp(d.z*.66+.46,0.,1.);
 let sun=max(0.,dot(d,normalize(vec3f(-.37,-.26,1.))));
 let streak=sin(17.*d.x+24.*d.y+2.*sin(d.x*5.+f.env.x*.24))*sin(d.y*33.-f.env.x*.34);
 return (mix(vec3f(.016,.092,.152),vec3f(.093,.57,.68),up)+vec3f(.27,.39,.39)*pow(sun,13.)+vec3f(.018,.029,.043)*up*streak)*(.12+.88*f.env.z);
}
@fragment fn sky(o:Screen)->@location(0) vec4f{
 let c=lens(o.view);let d=ray(c,o.uv);
 if o.view==EDIT{
  let edge=distance(o.uv,vec2f(.48,.55));
  var col=mix(vec3f(.175,.256,.326),vec3f(.066,.105,.151),smoothstep(.0,.8,edge));
  let t=(-f.size.z*.69-c.eye.z)/d.z;
  if t>0. && abs(d.z)>.025 && c.eye.z>0.{
   let q=(c.eye.xyz+d*t).xy;
   let z=abs(fract(q*4.+.5)-.5);
   let g=1.-smoothstep(.0,.018*t,min(z.x,z.y));
   let axis=1.-smoothstep(.0,.004*t,min(abs(q.x),abs(q.y)));
   col+=vec3f(.07,.1,.125)*(g*.58+axis)*exp(-length(q)*.43);
   // Contact cue on the drawing grid. Ocean cameras never use this pass.
   let footprint=q/max(vec2(.005),f.size.xy);
   let box=length(max(abs(footprint)-vec2(.325,.19),vec2f(.0)));
   let shadow=exp(-box*box*23.)*.29+exp(-dot(footprint,footprint)*2.6)*.11;
   col*=1.-shadow*smoothstep(.04,.28,-d.z);
  }
  return vec4f(col,1.);
 }
 return vec4f(water(d),1.);
}
@vertex fn vs(@location(0) p:vec3f,@location(1) n:vec3f,@location(2) rgb:vec3f,@location(3) mat:f32,@location(4) obj:f32,@builtin(instance_index) inst:u32)->Out{
 var o:Out;let i=inst%64u;let body=inst%128u>=64u;
 let cam=lens(inst);var pt=p;var normal=n;
 if body && i!=EDIT{
  pt=(f.rig*vec4f(p,1.)).xyz;
  normal=(f.rig*vec4f(n,0.)).xyz;
 }
 if mat==4.{pt.x+=sin(f.env.x*1.83+pt.y*3.11)*max(pt.z,0.)*.091;}
 if mat==8.{
  pt+=vec3f(.17*sin(f.env.x*.69+p.z),.21*cos(f.env.x*.62+p.y),sin(p.x+f.env.x*.38)*.26);
  pt+=(cam.right.xyz*n.x+cam.up.xyz*n.y)*.005*f.flags.z;
 }
 let dp=pt-cam.eye.xyz;
 let z=dot(dp,cam.dir.xyz);
 var h=cam.right.w;var v=cam.up.w;
 if cam.dir.w>.5{h=tan(h);v=tan(v);}
 o.pos=vec4f(dot(dp,cam.right.xyz)/h,dot(dp,cam.up.xyz)/v,z*1.0001-.009,z);
 if body && i<EXTERNAL && obj==f32(i+1u){o.pos=vec4f(0.,0.,-1.,1.);}
 o.n=normal;o.c=rgb;o.world=pt;o.tags=vec4f(mat,obj,f32(i),select(0.,1.,body));return o;
}
fn lamps(p:vec3f,n:vec3f,camera:vec3f)->vec3f{
 var lit=0.;
 var glow=0.;
 let enhanced=f.tune.z>.5;
 let local=(f.inv*vec4f(p,1.)).xyz/max(f.size.xyz*vec3f(.465,.433,.385),vec3f(.001));
 let path=p-camera;
 let viewdist=length(path);
 let probe=camera+path*min(.45,.38/max(.001,viewdist));
 let kappa=3./max(.3,f.env.y);
 for(var j=0u;j<u32(f.flags.y);j++){
  let l=f.lamps[j];if l.p.w<=0.{continue;}
  let delta=p-l.p.xyz;
  let dd=dot(delta,delta)+.00001;let d=delta*inverseSqrt(dd);
  let cone=dot(d,l.dir.xyz);
  if cone>l.dir.w{
    var k=smoothstep(l.dir.w,1.,cone);
    if enhanced{
      let org=(f.inv*vec4f(l.p.xyz,1.)).xyz/max(f.size.xyz*vec3f(.465,.433,.385),vec3f(.001));
      let step=local-org;
      let nearest=length(org+step*clamp(-dot(org,step)/max(dot(step,step),.00001),0.,1.));
      let fade=mix(.10,1.,smoothstep(.90,1.035,nearest));
      k=pow(clamp((cone-l.dir.w)/max(.0001,1.-l.dir.w),0.,1.),.65)*exp(-kappa*sqrt(dd))*fade*clamp(.36/max(.01,1.-l.dir.w),.45,4.);
    }
    lit+=l.p.w*k*max(0.,dot(n,-d))/(.35+dd);
  }
  if enhanced{
    let v=probe-l.p.xyz;
    let s=dot(v,v)+.001;
    let cos_a=dot(v,l.dir.xyz)*inverseSqrt(s);
    glow+=l.p.w*smoothstep(l.dir.w,1.,cos_a)/(.3+s);
  }
 }
 let haze=(1.-exp(-kappa*min(1.,viewdist)))*f.flags.z*min(2.,glow);
 return (vec3f(.97,1.,.94)*lit*2.4+vec3f(.09,.17,.16)*haze)*f.env.w;
}
@fragment fn fs(o:Out)->@location(0) vec4f{
 let mat=o.tags.x;let id=o.tags.y;let i=u32(o.tags.z);let hardware=o.tags.w>0.;
 if i==FUSION && f.stitch.z>1.5{return vec4f(1.);}
 let studio=i==EDIT||i==FUSION;
 let c=f.cam[i];let dp=o.world-c.eye.xyz;let dist=length(dp);
 let dir=dp/max(.00001,dist);let p=o.world;
 let n0=normalize(o.n);
 var n=select(n0,-n0,dot(n0,dir)>0.);
 var albedo=o.c;
 if mat==8.{
  if dot(o.n.xy,o.n.xy)>.82{discard;}
  return vec4f(water(dir)+vec3f(.31,.42,.44)*exp(-dist*.29)*f.flags.z,1.);
 }
 if mat==1.{
  let curl=sin(p.y*1.82+p.x*.75)+.73*sin(2.58*p.y-p.x*.89);
  let s=sin(19.*p.x+curl*3.+p.y*2.6+sin(p.x*5.4));
  let sand_noise=noise(p.xy*.97);
  albedo=mix(vec3f(.28,.36,.32),vec3f(.82,.78,.61),sand_noise*.66+.27);
  albedo*=.88+noise(p.xy*14.)*.23+hash(floor(p.xy*250.))*.09+.067*s;
  n=normalize(n+vec3f(.085*s,.024*s,0.));
 }
 if mat==10.{
  let u=abs(fract(p.xy+.5)-.5);
  albedo=mix(vec3f(.33,.53,.58),vec3f(.88,.92,.88),1.-smoothstep(.003,.017,min(u.x,u.y)));
  if abs(p.y)<.036{albedo=vec3f(.94,.78,.32);}
 }
 if mat==3.{
  albedo*=.67+.32*noise(p.xy*21.+p.z)+.32*noise(p.xy*8.-p.z*4.);
  albedo=mix(albedo,vec3f(.34,.38,.19),.3*max(n.z,0.));
 }
 if !hardware && mat==6.{
  albedo*=.88+.16*noise((p.xy+p.z)*17.);
 }
 let sun=normalize(vec3f(-.47,-.29,1.));
 let sun2=normalize(vec3f(.51,.62,.54));
 let spec=pow(max(dot(n,normalize(sun-dir)),.0),42.);
 let rim=pow(1.-max(0.,dot(n,-dir)),3.);
 var col=albedo;
 if studio{
  col=albedo*(.62+.30*max(dot(sun,n),0.)+.19*max(dot(sun2,n),0.)+.1*n.z)+spec*.25;
  if i==EDIT{
   // A soft underside fill follows the inspection camera. This has no
   // effect on simulated lighting or on the fusion input images.
   let fill=normalize(vec3f(.12,-.28,-1.));
   col+=albedo*(.32*max(0.,dot(fill,n))+.085*max(dot(-dir,n),0.)*max(-n.z,0.));
   col+=vec3f(.13,.14,.17)*pow(max(dot(n,normalize(fill-dir)),.0),36.);
  }
  col+=vec3f(.15,.23,.29)*rim;
  if i==EDIT && id>0. && id==f.flags.w && f.size.w>.5{col=mix(col,vec3f(.1,1.,.86),.55);}
 }else{
  let d2=dot(n,sun);
  var base=vec3f(.23,.393,.48)+vec3f(.59,.60,.55)*max(.0,d2)+vec3f(.09,.145,.16)*max(dot(n,sun2),.0);
  let uv=p.xy+p.z*.28;
  let t=f.env.x*.36;
  let s=sin(uv.x*3.+t+sin(uv.y*3.))+sin(uv.y*4.7-t+sin(uv.x*2.8))+sin(dot(uv,vec2f(6.,4.))+t);
  let wave=1.-smoothstep(0.,.42,abs(s));
  base+=vec3f(.11,.16,.15)*wave*max(d2,0.);
  if !hardware && p.z<.25{
   let b=(f.inv*vec4f(p,1.)).xyz;
   let shadow=dot(b.xy/(f.size.xy*.59),b.xy/(f.size.xy*.59));
   base*=1.-.52*exp(-shadow*1.37)*exp(-abs(b.z)*.4);
   if mat==1.{base*=1.-.26*exp(-abs(p.y-1.55)*4.);}
  }
  let light=lamps(p,n,c.eye.xyz);
  if hardware {base+=vec3f(.40,.14,.075)+.095*rim;}
  col=albedo*(base*f.env.z+light)+spec*(.09+select(0.,.25,hardware))*f.env.z;
  if mat==9.{col+=vec3f(.06,.29,.4)*rim;}
 }
 if mat==5. && id<0.{col+=vec3f(1.,1.,.9)*f.lamps[u32(-id)-1u].p.w*f.env.w*1.42;}
 if !studio{
  let d=dist/max(.1,f.env.y)*select(1.,.29,hardware&&i==EXTERNAL);
  let coeff=select(vec3f(2.12,1.14,1.08),vec3f(3.45,1.42,1.18),f.tune.z>.5);
  let tr=exp(-coeff*d);
  col=mix(water(dir),col,tr);
  if hardware && i==EXTERNAL {
    col=mix(col, albedo*vec3f(1.15,.92,.69)*(.58+.45*max(.0,n.z)+.09*rim)*f.env.z+spec*.32, .55);
  }
 }
 // Mark rig pixels. 250/255 remains opaque to the viewer and is ignored by the stitcher.
 return vec4f(clamp(col,vec3f(0.),vec3f(1.)),select(1.,.98,hardware && i<EXTERNAL));
}


// Map the equidistant sensor onto a five-face cubemap of the forward hemisphere.
struct Capture{ @location(0) color:vec4f, @builtin(frag_depth) depth:f32 }
fn measure(uv:vec2f,i:u32)->f32{
 let dims=vec2i(textureDimensions(depth_map));
 let at=clamp(vec2i(uv*vec2f(dims)),vec2i(0),dims-1);
 return textureLoad(depth_map,at,i32(i),0);
}
@fragment fn distort(o:Screen)->Capture{
 let cam=f.cam[o.view];let edge=vec2f(cam.right.w,cam.up.w);
 let a=(o.uv-vec2f(cam.lens.x,1.-cam.lens.y))*2.*edge;
 let r=length(a);
 let theta=inverse_radial(cam,r);
 if theta>PI*.4999{return Capture(vec4f(0.,0.,0.,.98),1.);}
 let wet=select(theta,asin(clamp(sin(theta)/cam.lens.z,0.,1.)),cam.lens.z>1.);
  let d=vec3f(a*sin(wet)/max(r,.000001),cos(wet));
 var uv=d.xy;var face=0u;
 let m=max(max(abs(d.x),abs(d.y)),d.z);
 if d.z<m{
  if abs(d.x)>=abs(d.y){
   uv=vec2f(-sign(d.x)*d.z,d.y);face=select(2u,1u,d.x>0.);
  }else{
   uv=vec2f(d.x,-sign(d.y)*d.z);face=select(4u,3u,d.y>0.);
  }
 }
 let q=(uv/m)*vec2f(.5,-.5)+.5;
 let z=measure(q,face);
 let zfront=select(1.0001-(1.0001-z)*m/max(d.z,.0001),1.,z>=1.);
 return Capture(textureSampleLevel(raw,samp,q,i32(face),0.),clamp(zfront,0.,1.));
}
fn no_data(uv:vec2f)->vec4f{
 if f.stitch.z>1.5{return vec4f(0.);}
 let dash=smoothstep(.84,.97,fract((uv.x*1.65+uv.y)*52.));
 return vec4f(vec3f(.054,.097,.13)+vec3f(.042,.048,.053)*dash,1.);
}
@fragment fn fuse(o:Screen)->@location(0) vec4f{
 let mode=u32(f.stitch.x);
 if mode==4u{return no_data(o.uv);}
 let radius=f.stitch.y;
 let c=f.cam[FUSION];
 var target_pos=vec3f(0.);
 if mode>=2u{
   let a=(.5-o.uv.x)*2.*PI+f.stitch.w;
   let elev=(o.uv.y-.5)*PI;
   if mode==2u{
    target_pos=vec3f(radius*cos(a),radius*sin(a),(o.uv.y-.5)*radius*1.23);
   }else{target_pos=radius*vec3f(cos(elev)*cos(a),cos(elev)*sin(a),sin(elev));}
 }else{
   let org=(f.inv*vec4f(c.eye.xyz,1.)).xyz;
   let d=(f.inv*vec4f(ray(c,o.uv),0.)).xyz;
   let vertical=ray(c,o.uv).z;
   let tground=-c.eye.z/min(-.000001,vertical);
   let ground=org+d*tground;
   target_pos=ground;
   if mode==0u && (length(ground.xy)>radius||vertical>=0.){
     let b=dot(org.xy,d.xy);let a=dot(d.xy,d.xy);
     let disc=b*b-a*(dot(org.xy,org.xy)-radius*radius);
     if disc<0.||a<.000001{return no_data(o.uv);}
     let t=(-b+sqrt(disc))/a;
     if t<=0.{return no_data(o.uv);}
     target_pos=org+d*t;
     if (f.rig*vec4f(target_pos,1.)).z < 0.||target_pos.z>radius*1.3{return no_data(o.uv);}
   }else if vertical>=0.||tground<=0.||length(ground.xy)>20.{return no_data(o.uv);}
 }
 let point=(f.rig*vec4f(target_pos,1.)).xyz;
 return blend_feeds(point,o.uv,false);
}
fn blend_feeds(point:vec3f,pixel:vec2f,use_depth:bool)->vec4f{
 var col=vec3f(0.);var sum=0.;var max_w=0.;var main=0u;
 var from_uv=vec2f(0.);
 var best_rgb=vec3f(0.);var next_rgb=vec3f(0.);var next_w=0.;var runner=0u;var next_uv=vec2f(0.);
 for(var i=0u;i<u32(f.flags.x);i++){
   let cam=f.cam[i];
   if cam.eye.w!=1.{continue;}
   let delta=point-cam.eye.xyz;
   let z=dot(delta,cam.dir.xyz);
   if z<=.01{continue;}
   var q=vec2f(dot(delta,cam.right.xyz),-dot(delta,cam.up.xyz))/z;
   if cam.dir.w>.5{
     let k=max(.000001,length(q));
     var alpha=atan(k);
     if cam.lens.z>1.{
       let sine=sin(alpha)*cam.lens.z;
       if sine>=1.{continue;}
       alpha=asin(sine);
     }
     q*=select(radial(cam,alpha),tan(alpha),cam.dir.w>2.5)/k;
   }
   q/=vec2f(cam.right.w,cam.up.w);
   q+=cam.lens.xy*2.-1.;
   let border=1.-max(abs(q.x),abs(q.y));
   if border<=0.{continue;}
   if use_depth{
    let visible=.009/(1.0001-measure(q*.5+.5,i));
    if abs(z-visible)>.016+.02*z{continue;}
   }
   let px=textureSampleLevel(raw,samp,q*.5+.5,i32(i),0.);
   if px.a<.995{continue;}
   let w=(.01+smoothstep(0.,.36,border))*pow(z/max(.01,length(delta)),1.25);
   let rgb=clamp(px.rgb*cam.gain.xyz,vec3f(0.),vec3f(1.));
   col+=rgb*w; sum+=w;
   if w>max_w{
      next_w=max_w;runner=main;next_rgb=best_rgb;next_uv=from_uv;
      best_rgb=rgb;max_w=w;main=i;from_uv=q*.5+.5;
   } else if w>next_w{
      next_rgb=rgb;next_w=w;runner=i;next_uv=q*.5+.5;
   }
 }
 if sum<=.00001{return no_data(pixel);}
 // Two linear unorm passes expose the actual pair at this same projection.
 // alpha = 0 where no camera contributed, 255 for the vehicle overlay.
 if f.stitch.z==41.{return vec4f(best_rgb,f32(main+1u)/255.);}
 if f.stitch.z==42.{
   if next_w<=0.{return vec4f(0.);}
   return vec4f(next_rgb,f32(runner+1u)/255.);
 }
 let gap=dot(abs(best_rgb-next_rgb),vec3f(1./3.));
 let adaptive=smoothstep(f.tune.y*.5,f.tune.y*1.5,gap);
 var strength=0.;
 if f.tune.x>.5 && next_w>0. {strength=select(adaptive,1.,f.tune.x>1.5);}
 let winner=mix(max_w/sum,1.,strength);
 if f.stitch.z>1.5{
   var share=winner;
   if f.stitch.z==3.+f32(main){
      if next_w==0. || strength>=1.{return vec4f(0.);}
      share=next_w/sum*(1.-strength);main=runner;from_uv=next_uv;
   }
   let xy=vec2u(round(clamp(from_uv,vec2f(0.),vec2f(1.))*1023.));
   let factor=min(100u,u32(round(100.*share)));
   return unpack4x8unorm(main | ((factor+1u)<<5u) | (xy.x<<12u) | (xy.y<<22u));
 }
 col=mix(col/sum,best_rgb,strength);
 if f.stitch.z>.5 {
   let tint=.55+.42*cos(vec3f(.0,2.1,4.2)+f32(main)*2.4);
   col=mix(col,tint,.71);
   if winner<.56{col+=.13;}
 }
 return vec4f(col,1.);
}

// Simulation-only RGB-D reprojection. Samples the depth captured from each
// lens, never samples the free camera or the world scene in this pass.
struct Surface {
 @builtin(position) pos:vec4f,
 @location(0) uv:vec2f,
 @location(1) z:f32,
 @location(2) valid:f32,
 @location(3) @interpolate(flat) layer:u32,
 @location(4) point:vec3f,
}
@vertex fn lift(@builtin(vertex_index) idx:u32, @builtin(instance_index) i:u32)->Surface{
 let cam=f.cam[i];let c=f.cam[FUSION];
 let uv=vec2f(f32(idx%193u)/192.,f32(idx/193u)/108.);
 let near=measure(uv,i);
 let z=.009/(1.0001-near);
 var s=(uv-cam.lens.xy)*vec2f(2.,-2.)*vec2f(cam.right.w,cam.up.w);
 if cam.dir.w>.5{
   let a=max(.000001,length(s));
   var alpha=inverse_radial(cam,a);
   if cam.lens.z>1.{alpha=asin(sin(alpha)/cam.lens.z);}
   s*=tan(alpha)/a;
 }
 let pt=cam.eye.xyz+z*(cam.dir.xyz+s.x*cam.right.xyz+s.y*cam.up.xyz);
 let dv=pt-c.eye.xyz;
 let t=dot(dv,c.dir.xyz);
 var v:Surface;
 v.pos=vec4f(dot(dv,c.right.xyz)/c.right.w,dot(dv,c.up.xyz)/c.up.w,1.0001*t-.009,t);
 v.z=z;v.layer=i;v.uv=uv;v.point=pt;
 v.valid=select(0.,1.,cam.eye.w==1. && near<1. && distance(pt,f.rig[3].xyz)<f.stitch.y*2.4);
 return v;
}
@fragment fn merge_depth(o:Surface)->@location(0) vec4f{
 if o.valid<.9999{discard;}
 let actual=.009/(1.0001-measure(o.uv,o.layer));
 // Reject interpolated triangles spanning unrelated foreground/background.
 if abs(o.z-actual)>.012+.014*actual{discard;}
 var px=textureSampleLevel(raw,samp,o.uv,i32(o.layer),0.);
 if px.a<.995{discard;}
 return blend_feeds(o.point,o.uv,true);
}
