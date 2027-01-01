// Dependency-free tests for the core of the 3D viewer: node --test scripts/viewer3d_test.js
const {test}=require('node:test');
const assert=require('node:assert/strict');
const V=require('../src/tools/viewer3d.js');
const HOOPS=[[1.575,7.5],[26.425,7.5]];
const row=(t,ball,x=20)=>V.pack({t,players:[{id:1,segment:0,team:'home',x,y:7.5,state:'visible'},{id:2,segment:0,team:'away',x:24,y:5,state:'lost'}],referees:[{id:1,segment:0,team:'none',x:9,y:14}],ball});
const held=h=>({state:'held',holder:h,x:20,y:7.5}),fly={state:'flight',x:3,y:3};
test('a pass is a parabola between two holders, not the shadow in the file',()=>{
  const F=[row(0,held(1)),row(.2,fly),row(.4,fly),row(.6,held(2))],S=V.flights(F,[],HOOPS);
  assert.equal(S.length,1);const b=V.at(F,S,.3).b;
  assert.ok(b.est&&b.x>20&&b.x<24&&b.z>1.4&&b.z<2.2);
});
test('a shot ends at the rim and falls when nobody holds the ball',()=>{
  const F=[row(0,held(1)),row(.5,fly),row(1,fly),row(1.2,{state:'loose',x:26,y:7.5})],S=V.flights(F,[{t:.5,side:'r'}],HOOPS);
  assert.deepEqual(S[0].b,[26.425,7.5,3.05]);assert.equal(S[1].fall,true);
  assert.ok(Math.abs(V.arc(S[1],1)[2]-.12)<1e-9);
  assert.ok(V.arc(S[1],.1)[2]<=3.05,'a falling ball never rises');
});
test('a measured height is kept',()=>{
  const F=[row(0,held(1)),row(.2,{...fly,z:2.5}),row(.4,held(2))];assert.equal(V.flights(F,[],HOOPS).length,0);
  const b=V.at(F,[],.2).b;assert.equal(b.z,2.5);assert.equal(b.est,false);
});
test('foot sports: the ball stays on the ground',()=>assert.equal(V.at([row(0,fly),row(.2,fly)],[],.1,false).b.z,.11));
test('no movement across holes and between tracking sections',()=>{
  const F=[row(0,held(1)),row(5,held(1),25)];assert.ok(V.at(F,[],.3));assert.equal(V.at(F,[],3),null);
  assert.equal(V.at([row(2,held(1))],[],1),null);
  const a=row(0,held(1)),b=row(1,held(1),25);b.p[0].s=1;assert.equal(V.at([a,b],[],.5).P[0].x,20);
});
test('home 1 and referee 1 are different people',()=>assert.equal(new Set(row(0,held(1)).p.map(p=>p.k)).size,3));
test('times',()=>{
  assert.equal(V.parseTime('12:30'),750);assert.equal(V.parseTime('1:02:03'),3723);assert.equal(V.parseTime('7,5'),7.5);
  for(const s of['','abc','1:','1:2:3:4'])assert.equal(V.parseTime(s),null);
  assert.equal(V.clock(59.96),'1:00.0');assert.equal(V.clock(3723),'1:02:03.0');
});
test('speed from positions',()=>{
  const F=Array.from({length:11},(_,i)=>row(i*.2,held(1),10+i*.8)),p=V.at(F,[],1).P[0];assert.ok(Math.abs(V.pace(F,p,1)-4)<1e-6);
});
test('incomplete poses are ignored',()=>{
  const p=V.pack({t:0,players:[{id:1,team:'home',x:1,y:1,pose:[[0,0,0,1]]}]});assert.equal(p.p[0].pose,null);
});
