"""Generate a local, self-contained view inspector. Only the video stays separate."""
import argparse,base64,hashlib,json,math,struct
from pathlib import Path
import numpy as np

def calibration(h):
    if h.get('projection')!='perspective':raise ValueError('Perspective required')
    sizes=[c.get('court_m',[28,15]) for c in h['courts']]
    if len(sizes)!=2 or not np.allclose(*sizes):raise ValueError('Inconsistent court dimensions')
    length,width=sizes[0]
    if min(length,width)<=0:raise ValueError('Bad dimensions')
    points=np.asarray([a['court'] for a in h['anchors']],float)
    rays=np.asarray([a['ray'] for a in h['anchors']],float)
    if len(points)<4 or not np.isfinite(points).all() or not np.isfinite(rays).all():raise ValueError('Invalid anchors')
    # Fit R ~ H [X,Y,1] without dividing by the forward component at the side lines.
    center=points.mean(axis=0)
    scale=np.linalg.norm(points-center,axis=1).mean()
    if scale<1e-6:raise ValueError('Identical points')
    normal=np.array([[1,0,-center[0]],[0,1,-center[1]],[0,0,scale]])/scale
    xy=np.c_[points,np.ones(len(points))]
    rows=[]
    for (x,y,z),q in zip(rays,xy@normal.T):
        rows.extend(np.kron([[0,-z,y],[z,0,-x],[-y,x,0]],q))
    _,sv,vt=np.linalg.svd(rows,full_matrices=False)
    if sv[-2]<1e-7*sv[0]:raise ValueError('Collinear or degenerate anchors')
    m=vt[-1].reshape(3,3)@normal
    if np.median(((xy@m.T)*rays).sum(axis=1))<0:m=-m
    if np.any(((xy@m.T)*rays).sum(axis=1)<=0):raise ValueError('Check court orientation')
    # Metric camera axes. The normal points from the floor towards the camera.
    u,s,v=np.linalg.svd(m[:,:2],full_matrices=False)
    if min(s)/max(s)<0.80:raise ValueError('Inconsistent camera scales, check left/right calibration')
    axes=u@v
    offset=m[:,2]/s.mean()
    up=np.cross(axes[:,0],axes[:,1])
    if up@offset>0:up=-up
    basis=np.column_stack([axes,up,offset])
    camera=-basis[:,:3].T@offset
    if camera[2]<0.1:raise ValueError('Camera height indeterminate')
    ground=basis[:,[0,1,3]]
    pred=rays@np.linalg.inv(ground).T
    if np.any(pred[:,2]<=0):raise ValueError('Ground points beyond horizon')
    err=np.linalg.norm(pred[:,:2]/pred[:,2:]-points,axis=1)
    return dict(basis=basis.tolist(),camera=camera.tolist(),court=[length,width],
                rms=float(np.sqrt(np.mean(err**2))),worst=float(max(err)),points=len(points),
                id=hashlib.sha256(json.dumps(h,sort_keys=True).encode()).hexdigest())

def prepare(source,dest,template):
    data=bytearray()
    last=-1
    gaps=0
    origin=None
    with source.open() as f:
        h=json.loads(next(f))
        cfg=calibration(h)
        fps=h['fps']
        if not 0<fps<1000:raise ValueError('Invalid fps')
        cfg.update(size=h['size'],viewport=h['viewport'],fps=fps)
        prev=-1
        for line in f:
            r=json.loads(line)
            i=r['frame']
            if i<=last:raise ValueError('Frame order')
            gaps+=i-last-1
            last=i
            pts=r.get('pts_us')
            if pts is not None and origin is None:origin=pts-i*1e6/fps
            t=(pts-origin)/1e6 if pts is not None else i/fps
            if t<=prev:raise ValueError('Non-monotonic video clock')
            prev=t
            flags=int(bool(r['skipped']))+2*int(not r['delivered'])
            data.extend(struct.pack('<dIIfffI',t,i,r['source'],r['yaw'],r['pitch'],r['vfov'],flags))
    if not data:raise ValueError('No frames')
    cfg.update(gaps=gaps,clock='PTS' if origin is not None else 'FPS')
    template=template.read_text()
    html=template.replace('/*CONFIG*/',json.dumps(cfg,allow_nan=False)).replace('/*DATA*/',base64.b64encode(data).decode())
    with dest.open('x') as out:out.write(html)
    print(f"{len(data)//32} frames, {gaps} missing, RMS {cfg['rms']:.3f} m, max {cfg['worst']:.3f} m")

if __name__=='__main__':
    a=argparse.ArgumentParser()
    a.add_argument('log',type=Path)
    a.add_argument('html',type=Path)
    args=a.parse_args()
    prepare(args.log,args.html,Path(__file__).with_name('viewer.html'))
