/* 3D viewer (alpha). Draws a result of `run --json` as a scene; coordinates are field metres
 * (x along the field, y from the far to the near side line, z up). The core part below has no
 * browser dependencies and is tested by scripts/viewer3d_test.js. */
'use strict';
const clamp=(v,a,b)=>Math.min(b,Math.max(a,v)),mix=(a,b,k)=>a+(b-a)*k,num=v=>typeof v==='number'&&isFinite(v);
const dist=(a,b)=>Math.hypot(a[0]-b[0],a[1]-b[1]),G=9.81;
const Viewer3DCore=(()=>{
// Poses are optional (`pose` of a player): 17 COCO joints [dx, dy, dz, confidence], metres from the
// middle of the hips along the field axes, null for a joint that was not found.
const ang=(P,a,b,c)=>{if(!P||[a,b,c].some(i=>!P[i]||P[i][3]<.35))return null;const u=[0,1,2].map(i=>P[a][i]-P[b][i]),v=[0,1,2].map(i=>P[c][i]-P[b][i]);return Math.acos(clamp((u[0]*v[0]+u[1]*v[1]+u[2]*v[2])/(Math.hypot(...u)*Math.hypot(...v)||1),-1,1))*180/Math.PI};
const hipH=p=>{const z=[15,16].filter(i=>p.pose[i]).map(i=>p.pose[i][2]);return p.z+(z.length?clamp(.09-Math.min(...z),.3,1.25):.95)};
// the ball between both hands, otherwise in the right one
function hands(p){const J=p.pose;if(!J)return null;const h=[[7,9],[8,10]].map(([e,w])=>J[w]&&(J[e]?[0,1,2].map(i=>J[w][i]+(J[w][i]-J[e][i])*.4):J[w])),both=h[0]&&h[1]&&Math.hypot(...[0,1,2].map(i=>h[0][i]-h[1][i]))<.5,q=both?[0,1,2].map(i=>(h[0][i]+h[1][i])/2):h[1]||h[0];return q?[p.x+q[0],p.y+q[1],Math.max(.12,hipH(p)+q[2])]:null}
const lerpPose=(a,b,k)=>!a||!b?(k<.5?a:b)||a||b:a.map((j,i)=>j&&b[i]?j.map((v,c)=>mix(v,b[i][c],k)):j||b[i]);
const okPose=P=>Array.isArray(P)&&P.length===17?P.map(j=>Array.isArray(j)&&num(j[0])&&num(j[1])&&num(j[2])?[j[0],j[1],j[2],num(j[3])?j[3]:1]:null):null;


  // Nobody is moved across a longer hole in the data, and nobody is shown for longer after the last frame.
  const MAX_GAP=1.5;
  const pack=r=>({t:r.t,p:(Array.isArray(r.players)?r.players:[]).concat((Array.isArray(r.referees)?r.referees:[]).map(q=>({...q,team:'ref'}))).filter(q=>q&&num(q.x)&&num(q.y)).map(q=>({k:(q.team==='ref'?'r':'p')+q.id,id:q.id,s:q.segment??0,m:q.team,gk:q.keeper===true,n:q.jersey??null,x:q.x,y:q.y,z:num(q.z)?q.z:0,pose:okPose(q.pose),dim:q.state==='occluded'||q.state==='lost'})),
    b:{s:r.ball?.state||'unknown',h:r.ball?.holder??null,x:num(r.ball?.x)?r.ball.x:null,y:num(r.ball?.y)?r.ball.y:null,z:num(r.ball?.z)?r.ball.z:null}});
  const arc=(s,k)=>{const T=s.t1-s.t0;return[mix(s.a[0],s.b[0],k),mix(s.a[1],s.b[1],k),mix(s.a[2],s.b[2],k)+G/2*T*T*k*(1-k)]};
  // Basketball only: a flight is a parabola between the last holder and the next contact. The
  // x/y of a flying ball in the file is its shadow through the camera and is not used. Foot sports
  // get no arcs: most passes roll, and nothing in the file tells which do not.
  function flights(F,shots,hoops){
    const S=[],pos=f=>{const h=f.b.s==='held'&&f.p.find(p=>p.id===f.b.h&&p.m!=='ref');if(h)return hands(h)||[h.x,h.y];return f.b.x!==null&&f.b.y!==null?[f.b.x,f.b.y]:null};
    for(let i=1;i<F.length;i++){
      const open=f=>f.b.s==='flight'||f.b.s==='unknown';if(!open(F[i]))continue;
      let j=i,fl=false,z=false;while(j<F.length&&open(F[j])){fl=fl||F[j].b.s==='flight';z=z||F[j].b.z!==null;j++}
      const p=F[i-1],n=F[j],a=pos(p);i=j;if(!fl||z||!n||!a)continue;
      const T=n.t-p.t,b=pos(n),sh=shots.find(s=>s.t>p.t-.6&&s.t<n.t+.1);if(T>(sh?4:2.5))continue;
      if(sh&&hoops.length===2){
        const H=sh.side==='l'?hoops[0]:sh.side==='r'?hoops[1]:dist(a,hoops[0])<dist(a,hoops[1])?hoops[0]:hoops[1],T1=Math.min(T,.56+.075*dist(a,H)),te=p.t+T1;
        S.push({t0:p.t,t1:te,a:[a[0],a[1],a[2]??2.4],b:[...H,3.05]});
        if(n.b.s==='held'&&b&&T-T1>.15)S.push({t0:te,t1:n.t,a:[...H,3.05],b:[b[0],b[1],b[2]??2]});
        else if(n.b.s==='loose')S.push({t0:te,t1:te+.773,a:[...H,3.05],b:[...H,.12],fall:true});
      }else if(b)S.push({t0:p.t,t1:n.t,a:[a[0],a[1],a[2]??1.4],b:[b[0],b[1],b[2]??(n.b.s==='loose'?.12:1.4)]});
    }
    return S;
  }
  const idx=(F,t)=>{let a=0,b=F.length-1;while(a<b){const m=(a+b+1)>>1;F[m].t<=t+1e-6?a=m:b=m-1}return a};
  const same=(f,p)=>f.p.find(q=>q.k===p.k&&q.s===p.s);
  function at(F,S,t,hand=true){
    if(!F.length)return null;
    const i=idx(F,t),f=F[i],g=F[Math.min(i+1,F.length-1)],d=g.t-f.t,near=d>0&&d<MAX_GAP,k=near?clamp((t-f.t)/d,0,1):0;
    if(f.t-t>.05||t-f.t>MAX_GAP||(d>=MAX_GAP&&t-f.t>.5))return null;
    const P=f.p.map(p=>{const q=near&&same(g,p);return q?{...p,x:mix(p.x,q.x,k),y:mix(p.y,q.y,k),z:mix(p.z,q.z,k),pose:lerpPose(p.pose,q.pose,k),v:[(q.x-p.x)/d,(q.y-p.y)/d]}:{...p,v:[0,0]}});
    const s=S.find(s=>t>s.t0&&t<s.t1);let b=null;
    if(s){const q=arc(s,(t-s.t0)/(s.t1-s.t0));b={x:q[0],y:q[1],z:q[2],est:true,seg:s}}
    else{
      const h=f.b.s==='held'&&P.find(p=>p.id===f.b.h&&p.m!=='ref');
      if(h)b={x:h.x,y:h.y,z:f.b.z??(hand?1.15+h.z*2.2:.11),h,est:f.b.z===null};
      else if(f.b.x!==null&&f.b.y!==null){const u=near&&g.b.x!==null&&g.b.y!==null&&g.b.s!=='held';b={x:u?mix(f.b.x,g.b.x,k):f.b.x,y:u?mix(f.b.y,g.b.y,k):f.b.y,z:f.b.z!==null?(u&&g.b.z!==null?mix(f.b.z,g.b.z,k):f.b.z):.11,est:f.b.z===null,lost:hand&&f.b.z===null&&f.b.s!=='loose'}}
    }
    return{P,b,i};
  }
  // m/s over about 0.8 s, so that the jitter of single frames does not show as speed
  function pace(F,p,t){const a=F[idx(F,t-.4)],b=F[idx(F,t+.4)],q=a&&same(a,p),r=b&&same(b,p),d=b&&a?b.t-a.t:0;return q&&r&&d>.2&&d<2?Math.hypot(r.x-q.x,r.y-q.y)/d:null}
  function parseTime(s){const m=String(s).trim().replace(',','.').split(':');if(!m[0]||m.length>3||m.some(v=>v===''||!isFinite(v)))return null;return m.reduce((a,b)=>a*60+ +b,0)}
  const clock=t=>{t=Math.max(0,Math.round(t*10)/10);const h=Math.floor(t/3600),m=Math.floor(t/60)%60,s=(t%60).toFixed(1);return(h?h+':'+String(m).padStart(2,'0'):m)+':'+s.padStart(4,'0')};
  return{pack,flights,arc,at,idx,pace,parseTime,clock,hands,hipH,ang,MAX_GAP};
})();
if(typeof module!=='undefined')module.exports=Viewer3DCore;

if(typeof document!=='undefined')(async()=>{
const{pack,flights,arc,at,idx,pace,parseTime,clock,hands,hipH,ang}=Viewer3DCore,$=i=>document.getElementById(i),q=new URLSearchParams(location.search);
document.documentElement.lang=LANG;
for(const e of document.querySelectorAll('[data-t]'))e.textContent=T(e.dataset.t);
for(const e of document.querySelectorAll('[data-t-aria]')){e.setAttribute('aria-label',T(e.dataset.tAria));e.title=T(e.dataset.tAria)}
document.title='RECO · '+T('v3d.title');
const say=t=>{if($('msg').textContent!==t)$('msg').textContent=t},dir=q.get('dir')||'',file=q.get('file')||'';
if(!file)return say(T('v3d.no_file'));
const api=async(p,b)=>{const r=await(await fetch(p,{method:'POST',body:JSON.stringify({...b,dir,file,lang:LANG})})).json();if(!r.ok)throw Error(r.error);return r};
let I;try{I=(await api('/api/viewer3d/info',{})).info}catch(e){return say(e.message)}
let R;try{R=new THREE.WebGLRenderer({antialias:true})}catch(e){return say(T('v3d.no_webgl'))}

// ---------- sport
const[L,W]=I.field,HOOP=I.sport==='basketball';
const SP={basketball:{ball:.122,pad:2,lw:.05,tag:.62,cam:1,ground:'wood'},futsal:{ball:.1,pad:2,lw:.08,tag:.7,cam:1.25,ground:'hall',goal:[3,2,1]},football:{ball:.11,pad:4,lw:.14,tag:1.05,cam:1.9,ground:'grass',goal:[7.32,2.44,2]}}[I.sport];
const TEAM={home:I.names.home||T('team.home'),away:I.names.away||T('team.away')},num1=(v,n=1)=>v.toLocaleString(LANG,{minimumFractionDigits:n,maximumFractionDigits:n});
const col={home:I.colors.home,away:I.colors.away,home_gk:I.colors.home_gk,away_gk:I.colors.away_gk,ref:I.colors.ref};
const kit=p=>p.gk&&col[p.m+'_gk']?p.m+'_gk':p.m,GREY='#8fa3ad';
$('height').textContent=T(HOOP?'v3d.height_arc':'v3d.height_ground');
$('src').textContent=file.split(/[\\/]/).pop()+' · '+T('sport.'+I.sport);
function label(e){
  const who=[TEAM[e.team],e.number??e.actor_number].filter(v=>v!=null).join(' ');let s;
  if(e.type==='score')s=HOOP?(e.points===1?T('v3d.point'):T('v3d.points',{n:e.points??'?'})):T('v3d.goal');
  else if(e.type==='sub')s=T('v3d.sub',{in:e.in??'?',out:e.out??'?'});else s=T('scene.'+e.kind);
  return s+(who?' · '+who:'');
}
const EV=I.events.map(e=>({...e,l:label(e)})),SHOTS=EV.filter(e=>e.type==='scene'&&/^(shot|free_throw)/.test(e.kind)&&e.phase!=='formation');

// ---------- scene
const st=$('stage'),S=new THREE.Scene(),C=new THREE.PerspectiveCamera(42,1,.1,600),V=(x,y,z=0)=>new THREE.Vector3(x-L/2,z,y-W/2);
R.outputEncoding=THREE.sRGBEncoding;R.setPixelRatio(Math.min(devicePixelRatio||1,2));R.setClearColor(0x0c2f3f);st.prepend(R.domElement);
R.domElement.setAttribute('aria-label',T('v3d.view_label'));
const O=new THREE.OrbitControls(C,R.domElement);O.enableDamping=true;O.maxPolarAngle=1.52;O.minDistance=2;O.maxDistance=L*2.5;
S.add(new THREE.HemisphereLight(0xffffff,0x8a8a7a,.6));const sun=new THREE.DirectionalLight(0xfff3e0,.5);sun.position.set(-8,20,10);S.add(sun);
const mat=(c,o)=>new THREE.MeshLambertMaterial({color:c,...o}),mesh=(g,m,x=0,y=0,z=0,p=S)=>{const o=new THREE.Mesh(g,m);o.position.set(x,y,z);p.add(o);return o};
{ // ground and line markings of the calibrated field as one texture
  const M=SP.pad,px=Math.min(72,4096/(L+2*M)),c=document.createElement('canvas');c.width=Math.round((L+2*M)*px);c.height=Math.round((W+2*M)*px);
  const x=c.getContext('2d'),edge={wood:'#0f6488',hall:'#1c4f86',grass:'#2f6b34'}[SP.ground];x.fillStyle=edge;x.fillRect(0,0,c.width,c.height);x.scale(px,px);x.translate(M,M);
  if(SP.ground==='wood'){let r=7;const rnd=()=>(r=r*16807%2147483647)/2147483647;for(let i=0;i*.125<W;i++){let a=-rnd()*2;while(a<L){const w=1.2+rnd()*1.6,u=Math.max(a,0);x.fillStyle=`hsl(${31+rnd()*4} ${56+rnd()*8}% ${63+rnd()*7}%)`;x.fillRect(u,i*.125,Math.max(0,Math.min(a+w,L)-u)+.01,Math.min(.13,W-i*.125));a+=w}}}
  else if(SP.ground==='hall'){x.fillStyle='#3f86c4';x.fillRect(0,0,L,W)}
  else{const n=Math.round(L/5.25);for(let i=0;i<n;i++){x.fillStyle=i%2?'#3d8442':'#468f4a';x.fillRect(i*L/n,0,L/n+.02,W)}}
  const path=l=>{x.beginPath();l.forEach((p,i)=>i?x.lineTo(...p):x.moveTo(...p))};
  if(HOOP){x.fillStyle=edge;I.lines.slice(1).filter(l=>l.length===5).forEach(l=>{path(l);x.fill()})}
  x.strokeStyle='#fff';x.lineWidth=SP.lw;I.lines.forEach((l,i)=>{if(HOOP&&i&&l.length>5&&Math.max(...l.map(p=>p[0]))-Math.min(...l.map(p=>p[0]))<.6)return;path(l);x.stroke()});
  const t=new THREE.CanvasTexture(c);t.encoding=THREE.sRGBEncoding;t.anisotropy=R.capabilities.getMaxAnisotropy();
  mesh(new THREE.PlaneGeometry(L+2*M,W+2*M),new THREE.MeshBasicMaterial({map:t})).rotation.x=-Math.PI/2;
}
I.goals.forEach(([gx,gy],i)=>{
  const g=new THREE.Group(),s=i?1:-1;g.position.copy(V(gx,gy));g.scale.x=s;S.add(g); // +x points away from the field
  if(HOOP){
    const steel=mat(0x24323a);mesh(new THREE.BoxGeometry(.3,2.9,.3),steel,3.075,1.45,0,g);mesh(new THREE.BoxGeometry(2.8,.16,.16),steel,1.725,3.05,0,g).rotation.z=-.12;
    mesh(new THREE.BoxGeometry(.04,1.05,1.8),mat(0xffffff,{transparent:true,opacity:.55}),.375,3.425,0,g);
    const e=new THREE.LineSegments(new THREE.EdgesGeometry(new THREE.BoxGeometry(.05,.45,.59)),new THREE.LineBasicMaterial({color:0xd8401f}));e.position.set(.355,3.28,0);g.add(e);
    mesh(new THREE.TorusGeometry(.225,.018,8,28),mat(0xe8481c),0,3.05,0,g).rotation.x=Math.PI/2;
    mesh(new THREE.CylinderGeometry(.225,.14,.42,12,4,true),new THREE.MeshBasicMaterial({color:0xffffff,wireframe:true,transparent:true,opacity:.6}),0,2.83,0,g);
  }else{
    const[w,h,d]=SP.goal,r=I.sport==='futsal'?.04:.06,m=mat(0xffffff),bar=(a,b)=>{const A=new THREE.Vector3(...a),B=new THREE.Vector3(...b),o=mesh(new THREE.CylinderGeometry(r,r,A.distanceTo(B),12),m,0,0,0,g);o.position.copy(A).lerp(B,.5);o.quaternion.setFromUnitVectors(new THREE.Vector3(0,1,0),B.sub(A).normalize())};
    bar([0,0,-w/2],[0,h,-w/2]);bar([0,0,w/2],[0,h,w/2]);bar([0,h,-w/2],[0,h,w/2]);
    const pts=[],st=I.sport==='futsal'?.25:.4,net=(a,b)=>pts.push(...a,...b),back=u=>[d*(1-.55*u),h*u]; // sloping back net
    for(let z=-w/2;z<=w/2+.01;z+=st){const[a,b]=back(1);net([d,0,z],[a,b,z]);net([a,b,z],[0,h,z])}
    for(let u=0;u<=1.001;u+=st/h){const[a,b]=back(u);net([a,b,-w/2],[a,b,w/2]);for(const z of[-w/2,w/2])net([0,b,z],[a,b,z])}
    const n=new THREE.BufferGeometry();n.setAttribute('position',new THREE.Float32BufferAttribute(pts,3));g.add(new THREE.LineSegments(n,new THREE.LineBasicMaterial({color:0xffffff,transparent:true,opacity:.4})));
  }
});

// ---------- figures
const GEO={leg:new THREE.CapsuleGeometry(.075,.36,3,8),arm:new THREE.CapsuleGeometry(.05,.27,3,8),torso:new THREE.CapsuleGeometry(.185,.4,4,12),head:new THREE.SphereGeometry(.125,16,12),hip:new THREE.CapsuleGeometry(.17,.1,4,12),foot:new THREE.BoxGeometry(.11,.08,.27),disc:new THREE.CircleGeometry(.42,28),ring:new THREE.RingGeometry(.5,.62,36)};
function tag(txt,c){const k=document.createElement('canvas');k.width=k.height=96;const x=k.getContext('2d'),n=parseInt(c.slice(1),16),lum=(n>>16)*.3+(n>>8&255)*.59+(n&255)*.11;x.fillStyle=c;x.beginPath();x.arc(48,48,44,0,7);x.fill();x.lineWidth=5;x.strokeStyle='#07354b';x.stroke();x.fillStyle=lum>140?'#07354b':'#fff';x.font='600 52px system-ui,sans-serif';x.textAlign='center';x.textBaseline='middle';x.fillText(txt,48,51);const T=new THREE.CanvasTexture(k);T.encoding=THREE.sRGBEncoding;const s=new THREE.Sprite(new THREE.SpriteMaterial({map:T,depthTest:false,transparent:true}));s.scale.set(SP.tag,SP.tag,1);s.position.y=2.32;s.renderOrder=5;return s}
function figure(team){
  const g=new THREE.Group(),m=mat(col[team]||'#8fa3ad'),sh=mat(team==='ref'?'#15191c':new THREE.Color(col[team]||'#8fa3ad').multiplyScalar(.72)),sk=mat('#c98f6b'),bk=mat('#1d2529'),B=new THREE.Group();g.add(B);
  const limb=(x,y,geo,mt,l)=>{const a=new THREE.Group();a.position.set(x,y,0);B.add(a);mesh(geo,mt[0],0,-l/2,0,a);const b=new THREE.Group();b.position.y=-l;a.add(b);mesh(geo,mt[1],0,-l/2,0,b);return[a,b]};
  const legs=[-1,1].map(s=>{const l=limb(s*.11,.93,GEO.leg,[sh,sk],.44);mesh(GEO.foot,bk,0,-.45,.06,l[1]);return l});
  const arms=[-1,1].map(s=>limb(s*.25,1.5,GEO.arm,[team==='ref'?m:sk,sk],.31));
  mesh(GEO.hip,sh,0,.98,0,B);const to=mesh(GEO.torso,m,0,1.3,0,B);to.scale.z=.72;mesh(GEO.head,sk,0,1.8,0,B);const hr=mesh(GEO.head,bk,0,1.835,-.02,B);hr.scale.set(1.04,.9,1.04);
  const d=mesh(GEO.disc,new THREE.MeshBasicMaterial({color:0x2a1503,transparent:true,opacity:.28,depthWrite:false}),0,.012,0,g);d.rotation.x=-Math.PI/2;
  S.add(g);return{g,B,legs,arms,d,team,mats:[m,sh,sk,bk],ph:0,rot:null,tag:null,n:undefined};
}
const UP=new THREE.Vector3(0,1,0),BONES=[[5,7,'arm',0],[7,9,'arm',1],[6,8,'arm',0],[8,10,'arm',1],[11,13,'leg',2],[13,15,'leg',1],[12,14,'leg',2],[14,16,'leg',1]],BL={arm:.27,leg:.36};
function rig(f){
  const g=new THREE.Group(),pale=f.mats.map(m=>{const c=m.clone();c.transparent=true;c.opacity=.28;return c}),full=f.mats.map(m=>m.clone());f.g.add(g);
  const mk=(geo)=>mesh(geo,full[0],0,0,0,g);
  return f.pr={g,pale,full,bones:BONES.map(b=>mk(GEO[b[2]])),torso:mk(GEO.torso),hip:mk(GEO.hip),head:mk(GEO.head),hair:mk(GEO.head),feet:[mk(GEO.foot),mk(GEO.foot)]};
}
function setPose(f,p){
  const q=f.pr||rig(f),J=p.pose,h=hipH(p),v=i=>J[i]?new THREE.Vector3(J[i][0],h+J[i][2],J[i][1]):null,lo=(...i)=>p.dim||i.some(k=>J[k]&&J[k][3]<.35),m=(k,l)=>(l?q.pale:q.full)[k];
  BONES.forEach(([a,b,g,k],i)=>{const o=q.bones[i],A=v(a),B=v(b);o.visible=!!(A&&B);if(!o.visible)return;const d=B.clone().sub(A),l=d.length()||.01;o.position.copy(A).lerp(B,.5);o.quaternion.setFromUnitVectors(UP,d.divideScalar(l));o.scale.set(1,l/BL[g],1);o.material=m(f.team==='ref'&&g==='arm'&&!k?0:k===0?2:k===1?2:1,lo(a,b))});
  const sl=v(5),sr=v(6),hl=v(11),hr=v(12),ok=sl&&sr&&hl&&hr;q.torso.visible=q.hip.visible=!!ok;let fw=new THREE.Vector3(0,0,1),top=new THREE.Vector3(0,h+.5,0);
  if(ok){const H=hl.clone().lerp(hr,.5);top=sl.clone().lerp(sr,.5);const y=top.clone().sub(H),l=y.length();y.normalize();const x=sl.clone().sub(sr).normalize(),z=x.clone().cross(y).normalize();x.crossVectors(y,z);fw=z;
    M4.makeBasis(x,y,z);q.torso.quaternion.setFromRotationMatrix(M4);q.torso.position.copy(H).lerp(top,.56);q.torso.scale.set(1,l/.56,.72);q.torso.material=m(0,lo(5,6));
    q.hip.quaternion.copy(q.torso.quaternion);q.hip.position.copy(H).addScaledVector(y,.02);q.hip.material=m(1,lo(11,12))}
  const e=v(3)&&v(4)?v(3).lerp(v(4),.5):v(0)?v(0).addScaledVector(fw,-.11):top.clone().add(new THREE.Vector3(0,.24,0)),fh=v(0)?v(0).sub(e):fw.clone();fh.y=0;if(fh.lengthSq()<1e-5)fh.copy(fw);fh.normalize();
  q.head.position.copy(e);q.head.material=m(2,lo(0));q.hair.position.copy(e).addScaledVector(fh,-.02);q.hair.position.y+=.035;q.hair.scale.set(1.04,.9,1.04);q.hair.material=m(3,lo(0));
  [15,16].forEach((k,i)=>{const o=q.feet[i],a=v(k);o.visible=!!a;if(a){o.position.copy(a).addScaledVector(fw,.06);o.position.y-=.05;o.rotation.y=Math.atan2(fw.x,fw.z);o.material=m(3,lo(k))}});
  return e.y+.5;
}
const figs=new Map(),ball=mesh(new THREE.SphereGeometry(SP.ball,24,16),mat(HOOP?0xf27a1e:0xffffff,{transparent:true}));
for(const a of[[0,0],[Math.PI/2,0],[0,Math.PI/2]]){const r=mesh(new THREE.TorusGeometry(SP.ball,SP.ball*.035,6,32),mat(0x22150c),0,0,0,ball);r.rotation.set(a[0],a[1],0)}
const flat=(g,c,o=1)=>{const m=mesh(g,new THREE.MeshBasicMaterial({color:c,transparent:o<1,opacity:o,depthWrite:o===1}));m.rotation.x=-Math.PI/2;return m};
const bsh=flat(new THREE.CircleGeometry(SP.ball*1.15,20),0x120a04,.45),bmk=flat(new THREE.RingGeometry(SP.tag*.42,SP.tag*.56,32),0xff8a2b,.95),ring=flat(GEO.ring,0xff6a00);
const N=900,dots=new THREE.InstancedMesh(new THREE.CircleGeometry(SP.tag*.13,10),new THREE.MeshBasicMaterial({transparent:true,opacity:.85}),N);dots.frustumCulled=false;S.add(dots);
const gapL=mesh(new THREE.BoxGeometry(1,.02,SP.lw),new THREE.MeshBasicMaterial({color:0x0c2f3f}));
const M4=new THREE.Matrix4(),Q=new THREE.Quaternion().setFromEuler(new THREE.Euler(-Math.PI/2,0,0)),one=new THREE.Vector3(1,1,1),K=new THREE.Color();
const show={pose:true,trail:true,arc:true,num:true,gap:true};
let F=[],SEG=[],win=null,now=I.t0,playing=false,lastDraw=null,cam='side',tube=null,tubeS=null,asked=0,loading=false,focus=null;

// ---------- frames: a window around the play position, the next one fetched ahead
async function load(t,quiet){
  const id=++asked,from=Math.max(I.t0,t-5),to=t+75;loading=true;if(!quiet)say(T('v3d.buffering'));
  try{const w=(await api('/api/viewer3d/frames',{from,to})).window;if(id!==asked)return;
    F=w.rows.map(pack);SEG=HOOP?flights(F,SHOTS,I.goals):[];win=[from,to];tubeS=null;if(tube){S.remove(tube);tube=null}say('');
  }catch(e){if(id===asked){setPlay(false);win=[from,to];say(e.message)}}finally{if(id===asked)loading=false}
}
const inside=t=>win&&t>=win[0]&&t<=win[1];
function need(){if(!inside(now)){if(!loading)void load(now)}else if(!loading&&win[1]<I.t1&&win[1]-now<20)void load(now,true)}

const mk=[['m1',HOOP?'holder':'nearest'],['m2','opponent'],['m3',HOOP?'to_hoop':'to_goal'],['m5','pace'],...(HOOP?[['m4','height_est']]:[]),...(I.pose?[['m6','elbow'],['m7','knee']]:[])];
$('now').innerHTML=mk.map(([i,k])=>`<div><dt id="l${i}">${T('v3d.'+k)}</dt><dd id="${i}">–</dd></div>`).join('');
const set=(i,t)=>{const e=$(i);if(e&&e.textContent!==t)e.textContent=t};

function draw(dt){
  const s=inside(now)?at(F,SEG,now,HOOP):null;if(!s){for(const f of figs.values())f.g.visible=false;ball.visible=bsh.visible=bmk.visible=ring.visible=gapL.visible=false;dots.count=0;if(tube)tube.visible=false;mk.forEach(([i])=>set(i,'–'));if(inside(now)&&!loading)say(T('v3d.gap'));set('time',clock(now));$('seek').value=now;return}
  if(!loading)say('');if(tube)tube.visible=true;
  const moved=lastDraw===null?0:Math.abs(now-lastDraw),live=new Set();lastDraw=now;
  const nh=s.b&&s.b.h;let on=nh||null; // the player the numbers below are about
  if(!on&&!HOOP&&s.b){let d=3;for(const p of s.P)if(TEAM[p.m]){const e=dist([p.x,p.y],[s.b.x,s.b.y]);if(e<d){d=e;on=p}}}
  for(const p of s.P){
    live.add(p.k);const k=kit(p);let f=figs.get(p.k);
    if(!f||f.team!==k){if(f)S.remove(f.g);f=figure(k);figs.set(p.k,f)}
    if(f.n!==p.n){if(f.tag)f.g.remove(f.tag);f.tag=p.n!=null?tag(String(p.n),col[k]||GREY):null;if(f.tag)f.g.add(f.tag);f.n=p.n}
    if(f.tag)f.tag.visible=show.num;
    f.g.visible=true;f.g.position.copy(V(p.x,p.y));
    const po=show.pose&&p.pose;f.B.visible=!po;const top=po?setPose(f,p):2.1+SP.tag*.35+p.z;if(f.tag)f.tag.position.y=top;if(f.pr)f.pr.g.visible=!!po;
    const v=Math.hypot(...p.v),sp=clamp(v/5,0,1),has=nh&&nh.k===p.k;
    let r=v>1.2?Math.atan2(p.v[0],p.v[1]):s.b?Math.atan2(s.b.x-p.x,s.b.y-p.y):f.rot||0;
    if(has&&v<=1.2&&I.goals.length===2){const H=I.goals[p.x>L/2?1:0];r=Math.atan2(H[0]-p.x,H[1]-p.y)}
    if(f.rot===null||moved>.4)f.rot=r;else{let d=(r-f.rot)%(2*Math.PI);if(d>Math.PI)d-=2*Math.PI;if(d<-Math.PI)d+=2*Math.PI;f.rot+=d*Math.min(1,moved*9)}
    f.B.rotation.y=f.rot;f.ph+=moved*v*2.6;
    const up=HOOP&&p.z>.03,def=HOOP&&p.m!=='ref'&&!has&&nh&&nh.m!==p.m;
    [0,1].forEach(i=>{const w=Math.sin(f.ph+i*Math.PI),l=f.legs[i],a=f.arms[i],o=i?1:-1,bend=up?.1:.14+(def?.22:0);
      l[0].rotation.x=-w*.85*sp-bend;l[1].rotation.x=bend*1.9+Math.max(0,-Math.cos(f.ph+i*Math.PI))*1.2*sp;
      if(up){a[0].rotation.set(-2.75,0,0);a[1].rotation.x=-.25}
      else if(has){a[0].rotation.set(-.75,0,-o*.22);a[1].rotation.x=-.75}
      else if(def&&v<3){a[0].rotation.set(-.5,0,o*.75);a[1].rotation.x=-.6}
      else{a[0].rotation.set(w*.7*sp-.05,0,o*.12);a[1].rotation.x=-.25-sp*1.1}});
    f.B.position.y=up?p.z:p.z-(def?.045:.012);
    if(f.dim!==p.dim){f.dim=p.dim;f.mats.forEach(m=>{m.transparent=p.dim;m.opacity=p.dim?.35:1;m.needsUpdate=true})}
  }
  for(const[k,f]of figs)if(!live.has(k))f.g.visible=false;
  // ball
  ball.visible=bsh.visible=!!s.b;bmk.visible=!!s.b&&!HOOP;ring.visible=!!on;if(on)ring.position.copy(V(on.x,on.y,.02));
  if(s.b){let{x,y,z}=s.b;
    if(nh&&HOOP){const w=show.pose&&hands(nh);if(w){x=w[0];y=w[1];if(s.b.est)z=w[2]}else{const r=figs.get(nh.k).rot,o=nh.z>.03?.12:.4;x+=Math.sin(r)*o;y+=Math.cos(r)*o}}
    ball.position.copy(V(x,y,Math.max(z,SP.ball)));bsh.position.copy(V(x,y,.016));bmk.position.copy(V(x,y,.018));bsh.scale.setScalar(1+z*.25);ball.material.opacity=s.b.lost?.4:1}
  const seg=show.arc?[...SEG].reverse().find(q=>now>=q.t0&&now<q.t1+1.2&&!q.fall)||null:null;
  if(seg!==tubeS){if(tube){S.remove(tube);tube.geometry.dispose()}tube=null;tubeS=seg;if(seg){const pts=[];for(let i=0;i<=28;i++)pts.push(V(...arc(seg,i/28)));tube=mesh(new THREE.TubeGeometry(new THREE.CatmullRomCurve3(pts),56,.028,6),new THREE.MeshBasicMaterial({color:0xff8a2b,transparent:true,opacity:.8}))}}
  // trails of the last 3 s, only within the same tracking section
  let c=0;if(show.trail){const by=new Map(s.P.map(p=>[p.k,p]));for(let u=1;u<=15;u++){const t=now-u*.2,f=F[idx(F,t)];if(!f||f.t>t+.01)break;for(const p of f.p){const q=by.get(p.k);if(p.m==='ref'||c>=N||!q||q.s!==p.s)continue;M4.compose(V(p.x,p.y,.018),Q,one);dots.setMatrixAt(c,M4);dots.setColorAt(c++,K.set(col[kit(p)]||GREY))}}}
  dots.count=c;dots.instanceMatrix.needsUpdate=true;if(dots.instanceColor)dots.instanceColor.needsUpdate=true;
  // numbers
  let o=null,od=1e9;if(on)for(const p of s.P)if(TEAM[p.m]&&p.m!==on.m){const d=dist([p.x,p.y],[on.x,on.y]);if(d<od){od=d;o=p}}
  gapL.visible=!!o&&show.gap&&od<15;if(gapL.visible){const a=V(on.x,on.y,.025),b=V(o.x,o.y,.025);gapL.position.copy(a).lerp(b,.5);gapL.scale.x=Math.max(od,.01);gapL.rotation.y=-Math.atan2(b.z-a.z,b.x-a.x)}
  const m=v=>num1(v)+' m',v=on&&pace(F,on,now),deg=(...j)=>{const a=nh&&ang(nh.pose,...j);return a?Math.round(a)+'°':'–'};
  set('m1',on?`${TEAM[on.m]||T('v3d.unclear')} ${on.n??''}`.trim():s.b?.seg?T('v3d.in_flight'):HOOP&&s.b&&!s.b.lost?T('v3d.loose'):HOOP||!s.b?T('v3d.unclear'):'–');
  set('m2',o?m(od):'–');set('m3',s.b&&I.goals.length?m(Math.min(...I.goals.map(g=>dist(g,on?[on.x,on.y]:[s.b.x,s.b.y])))):'–');set('m5',v!=null&&on?num1(v*3.6,0)+' km/h':'–');
  set('m4',s.b&&!s.b.lost?m(ball.position.y):'–');set('lm4',T(s.b&&!s.b.est?'v3d.height':'v3d.height_est'));set('m6',deg(6,8,10));set('m7',deg(12,14,16));
  set('time',clock(now));$('seek').value=now;$('seek').setAttribute('aria-valuetext',clock(now));
  let e=null;for(const q of EV){if(q.t>now+.01)break;if(now-q.t<1.8)e=q}set('cap',e?e.l:'');
  const P=s.P.filter(p=>TEAM[p.m]);focus=s.b?[s.b.x,s.b.y]:P.length?[P.reduce((a,p)=>a+p.x,0)/P.length,P.reduce((a,p)=>a+p.y,0)/P.length]:focus;
  if(cam==='ball'&&focus){const d=V(...focus,1.2).sub(O.target).multiplyScalar(Math.min(1,dt*3));O.target.add(d);C.position.add(d)}
}

// ---------- the game video
// While it plays, the video is the clock and the scene follows, so the two cannot drift apart.
// Result times are video times. Without a usable video at `now` the page keeps its own clock.
const vid=$('video'),box=$('vid'),views=$('views'),mem=(k,v)=>{try{if(v===undefined)return localStorage.getItem('v3d.'+k);localStorage.setItem('v3d.'+k,v)}catch(e){return null}};
const MODES={off:'video_off',pip:'video_pip',side:'video_side',stack:'video_stack'};let mode='off',want=true,vpath='',wide=0,pos=[1,0];
const vsay=t=>{if($('vmsg').textContent!==t)$('vmsg').textContent=t;box.classList.toggle('bad',!!t)};
const vlen=()=>isFinite(vid.duration)?vid.duration:0,usable=()=>mode!=='off'&&vid.readyState>=1&&!vid.error&&now<vlen()-.05;
function place(){if(mode!=='pip'){box.style.left=box.style.top='';return}const g=12,w=Math.max(0,views.clientWidth-box.offsetWidth-2*g),h=Math.max(0,views.clientHeight-box.offsetHeight-2*g);box.style.left=g+pos[0]*w+'px';box.style.top=g+pos[1]*h+'px'}
function setMode(m,keep=true){
  mode=MODES[m]?m:'off';wide=0;want=true;views.className=mode;if(keep)mem('mode',mode);
  document.querySelectorAll('#vmode button').forEach(b=>b.setAttribute('aria-pressed',b.dataset.k===mode));
  $('vsize').hidden=mode!=='pip';$('vsound').hidden=$('vname').hidden=$('vpick').hidden=mode==='off';
  if(mode==='off')vid.pause();else if(!vpath)vsay(T('v3d.video_none'));place();
}
function setVideo(path,sure){
  vpath=path;want=true;vsay(T('v3d.video_load'));vid.src='/api/viewer3d/video?p='+encodeURIComponent(path);
  $('vname').textContent=path.split(/[\\/]/).pop()+(sure?'':' – '+T('v3d.video_check'));$('vname').classList.toggle('warn',!sure);
}
vid.onloadedmetadata=()=>{vsay('');want=true;place();if(vlen()<I.t1-2){$('vname').textContent=vpath.split(/[\\/]/).pop()+' – '+T('v3d.video_short');$('vname').classList.add('warn')}};
vid.onerror=()=>{if(vpath)vsay(T(vid.error&&vid.error.code===4?'v3d.video_format':'v3d.video_error'))};
function clockVideo(dt){ // moves `now` while playing and keeps the picture at `now` while paused
  const run=playing&&inside(now);
  if(!usable()){if(!vid.paused)vid.pause();if(mode!=='off'&&vid.readyState>=1&&!vid.error)vsay(now>=vlen()-.05?T('v3d.video_end'):'');if(run){now=clamp(now+dt*+$('speed').value,I.t0,I.t1);want=true}return}
  vsay('');
  if(vid.seeking)return;
  // a hair behind the frame's own time, otherwise rounding shows the picture before it
  if(want||(!run&&Math.abs(vid.currentTime-now)>.012)){want=false;if(Math.abs(vid.currentTime-now-.002)>.004){vid.currentTime=now+.002;return}}
  if(!run){if(!vid.paused)vid.pause();return}
  const r=+$('speed').value;if(vid.playbackRate!==r)vid.playbackRate=r;
  if(vid.paused){vid.play().catch(e=>{if(e.name==='NotAllowedError'&&!vid.muted){vid.muted=true;$('vsound').setAttribute('aria-pressed',false)}});return}
  if(vid.readyState>=3)now=clamp(vid.currentTime,I.t0,I.t1);
}
$('vsize').oninput=e=>{box.style.setProperty('--w',e.target.value+'%');mem('size',e.target.value);place()};
$('vsound').onclick=()=>{vid.muted=!vid.muted;$('vsound').setAttribute('aria-pressed',!vid.muted)};
$('vpick').onclick=async()=>{try{const r=await api('/api/dialog',{kind:'file',prompt:T('v3d.video_pick')});if(r.path){setVideo(r.path,true);mem('file:'+dir+'|'+file,r.path)}}catch(e){vsay(e.message)}};
box.onpointerdown=e=>{if(mode!=='pip')return;e.preventDefault();box.setPointerCapture(e.pointerId);const g=12,x=e.clientX-box.offsetLeft,y=e.clientY-box.offsetTop;
  box.onpointermove=m=>{const w=views.clientWidth-box.offsetWidth-2*g,h=views.clientHeight-box.offsetHeight-2*g;pos=[w>0?clamp((m.clientX-x-g)/w,0,1):0,h>0?clamp((m.clientY-y-g)/h,0,1):0];place()};
  box.onpointerup=box.onpointercancel=()=>{box.onpointermove=null;mem('pos',pos.map(v=>v.toFixed(3)).join())}};

// ---------- cameras and controls
const side=()=>focus&&focus[0]<L/2?-1:1;
const CAMS={side:'cam_side',top:'cam_top',goal:HOOP?'cam_hoop':'cam_goal',ball:'cam_ball'};
function setCam(k){cam=k;const a=C.aspect,tan=Math.tan(C.fov*Math.PI/360),wide=(L+2*SP.pad)/2/tan/a,tall=(W+2*SP.pad)/2/tan,s=side(),f=focus?V(...focus,1.2):new THREE.Vector3(0,1,0);let t,p;
  if(k==='top'){t=new THREE.Vector3();p=new THREE.Vector3(0,Math.max(wide,tall),.02)}
  else if(k==='goal'){t=new THREE.Vector3(s*L*.18,.8,0);p=new THREE.Vector3(s*(L/2+5.5*SP.cam),5.2*SP.cam,0)}
  else if(k==='ball'){t=f;p=new THREE.Vector3(f.x-s*5.5*SP.cam,4.2*SP.cam,f.z+6.5*SP.cam)}
  else if(a<1.3){t=new THREE.Vector3(s*L*.21,0,0);p=t.clone().add(new THREE.Vector3(-s*9,11,17).multiplyScalar(clamp(1.05/a,.8,1.2)*L/28))}
  else{t=new THREE.Vector3(0,0,W*.04);p=t.clone().add(new THREE.Vector3(0,9.5,19).setLength(wide*1.1))}
  O.target.copy(t);C.position.copy(p);O.update();document.querySelectorAll('#cams button').forEach(b=>b.setAttribute('aria-pressed',b.dataset.k===k))}
const btns=(el,list)=>{el.innerHTML=list.map(([k,l,on])=>`<button class="btn" data-k="${k}" aria-pressed="${on}">${T('v3d.'+l)}</button>`).join('')};
btns($('cams'),Object.entries(CAMS).map(([k,l])=>[k,l,false]));$('cams').onclick=e=>{const b=e.target.closest('button');if(b)setCam(b.dataset.k)};
btns($('tog'),[...(I.pose?[['pose','poses',true]]:[]),['trail','trails',true],...(HOOP?[['arc','arc',true]]:[]),['num','numbers',true],['gap','marking',true]]);
$('tog').onclick=e=>{const b=e.target.closest('button');if(b){show[b.dataset.k]=!show[b.dataset.k];b.setAttribute('aria-pressed',show[b.dataset.k])}};
const setPlay=p=>{playing=p;$('play').textContent=T(p?'v3d.pause':'v3d.play')},go=t=>{now=clamp(t,I.t0,I.t1);want=true};
$('play').onclick=()=>{if(!playing&&now>=I.t1-.01)go(I.t0);setPlay(!playing)};
$('seek').min=I.t0;$('seek').max=I.t1;$('seek').disabled=false;$('seek').oninput=e=>{setPlay(false);go(+e.target.value)};
const step=d=>{setPlay(false);if(F.length)go(F[clamp(idx(F,now)+d,0,F.length-1)].t)};$('back').onclick=()=>step(-1);$('fwd').onclick=()=>step(1);
$('jump').onchange=e=>{const t=parseTime(e.target.value);if(t!==null)go(t)};
addEventListener('keydown',e=>{if(e.target.closest('input,select,button,a'))return;if(e.key===' '){e.preventDefault();$('play').click()}if(e.key==='ArrowLeft')step(-1);if(e.key==='ArrowRight')step(1)});
$('ticks').innerHTML=EV.slice(0,500).map(e=>`<i style="left:calc(8px + (100% - 16px)*${clamp((e.t-I.t0)/Math.max(I.t1-I.t0,.1),0,1)})"></i>`).join('');
$('ev').replaceChildren(...EV.slice(0,500).map(e=>{const b=document.createElement('button'),c=document.createElement('b');b.className='btn';c.textContent=clock(e.t).split('.')[0];b.append(c,e.l);b.onclick=()=>{go(e.t-2);setPlay(true)};return b}));
if(!EV.length)$('ev').textContent=T('v3d.no_events');
btns($('vmode'),Object.entries(MODES).map(([k,l])=>[k,l,false]));$('vmode').onclick=e=>{const b=e.target.closest('button');if(b)setMode(b.dataset.k)};
{const s=+mem('size');if(s>=18&&s<=75)$('vsize').value=s;box.style.setProperty('--w',$('vsize').value+'%');const p=(mem('pos')||'').split(',').map(Number);if(p.length===2&&p.every(v=>v>=0&&v<=1))pos=p;
  const own=mem('file:'+dir+'|'+file);if(own)setVideo(own,true);else if(I.video)setVideo(I.video.path,I.video.sure);setMode(mem('mode')||(vpath?'pip':'off'),false)}
const size=()=>{const w=st.clientWidth,h=st.clientHeight;if(!w||!h)return;R.setSize(w,h,false);C.aspect=w/h;C.updateProjectionMatrix();if(w!==wide){wide=w;setCam(cam)}};new ResizeObserver(size).observe(st);new ResizeObserver(place).observe(views);new ResizeObserver(place).observe(box);size();
const start=parseTime(q.get('at')||'');go(start??I.t0);await load(now);draw(0);setCam(HOOP?'side':'ball');
let last=performance.now();
requestAnimationFrame(function loop(n){const dt=Math.min(.1,(n-last)/1000);last=n;need();clockVideo(dt);if(playing&&now>=I.t1-.001)setPlay(false);draw(dt);O.update();R.render(S,C);requestAnimationFrame(loop)});
})();
