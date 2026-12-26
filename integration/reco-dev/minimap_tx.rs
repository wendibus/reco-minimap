// Linux only. Included in reco-core's session/pose.rs by install.py.
use crate::detect::detector::{ChromaPlanes, Detection, DetectorFrame, YuvView};
use crate::geometry::CameraIndex;
use std::{os::unix::net::UnixDatagram, sync::OnceLock, time::Instant};

struct Sender {
    socket: UnixDatagram,
    path: std::path::PathBuf,
    start: Instant,
    board: Option<[usize;5]>,
    shot: Option<[usize;5]>,
    ids: [u16;3],
}
fn roi(key: &str) -> Option<[usize;5]> {
    let v = std::env::var(key).ok()?;
    v.split(',').map(str::parse).collect::<Result<Vec<_>,_>>().ok()?.try_into().ok()
}

fn sample(f: &YuvView<'_>, x: usize, y: usize, rgb: bool, out: &mut Vec<u8>) {
    let w = f.width as usize;
    let l = f.y[y*w+x];
    if !rgb { out.push(l); return; }
    let i = (y/2)*(w/2)+x/2;
    let (u,v) = match &f.chroma {
        ChromaPlanes::Nv12{uv} => (uv[2*i],uv[2*i+1]),
        ChromaPlanes::Yuv420p{u,v} => (u[i],v[i]),
    };
    let (c,d,e) = (298*(l as i32-16), u as i32-128, v as i32-128);
    for a in [c+409*e,c-100*d-208*e,c+516*d] {
        out.push(((a+128)>>8).clamp(0,255) as u8);
    }
}
fn crop(f: &YuvView<'_>, rect:[usize;4], size:[usize;2], rgb:bool, out:&mut Vec<u8>) -> bool {
    let [x,y,w,h]=rect;
    let [a,b]=size;
    if w==0 || h==0 || x.saturating_add(w)>f.width as usize || y.saturating_add(h)>f.height as usize {return false;}
    for j in 0..b {
        for i in 0..a {sample(f,x+i*w/a,y+j*h/b,rgb,out);}
    }
    true
}

pub(super) fn send(frames:&[(CameraIndex,DetectorFrame<'_>)], dets:&[Detection], times:&[i64]) {
    static TX: OnceLock<Option<Sender>> = OnceLock::new();
    let Some(tx)=TX.get_or_init(|| {
        let path=std::env::var_os("RECO_MINIMAP_SOCKET")?.into();
        let socket=UnixDatagram::unbound().ok()?;
        socket.set_nonblocking(true).ok()?;
        let ids = match std::env::var("RECO_CLASSES") {
            Ok(raw) => raw.split(',').map(str::parse).collect::<Result<Vec<u16>,_>>().ok()?.try_into().ok()?,
            Err(_) => [0,1,2],
        };
        Some(Sender{socket,path,start:Instant::now(),board:roi("RECO_BOARD"),shot:roi("RECO_SHOT"),ids})
    }) else {return};
    // Cap crop preparation independently of the camera's detector interval.
    static LAST: std::sync::atomic::AtomicU64=std::sync::atomic::AtomicU64::new(0);
    let elapsed=tx.start.elapsed();
    let stamp=elapsed.as_micros() as u64;
    let last=LAST.load(std::sync::atomic::Ordering::Relaxed);
    if last!=0 && stamp.saturating_sub(last)<100_000 {return;}
    LAST.store(stamp.max(1),std::sync::atomic::Ordering::Relaxed);
    let get=|cam:usize| frames.iter().find_map(|(id,f)| match f {
        DetectorFrame::Yuv(y) if *id==cam => Some(y), _=>None,
    });
    if get(0).is_none() || get(1).is_none() {
        static WARN: std::sync::Once=std::sync::Once::new();
        WARN.call_once(|| eprintln!("reco-minimap requires two CPU NV12/I420 cameras"));
        return;
    }
    let mut bytes=Vec::with_capacity(180000);
    let mut flags=0u8;
    for (roi,size,bit) in [(tx.board,[320,96],1),(tx.shot,[96,32],2)] {
        if let Some([cam,x,y,w,h])=roi {
            if let Some(f)=get(cam) {
                if crop(f,[x,y,w,h],size,false,&mut bytes) {flags|=bit;}
            }
        }
    }
    let mut rows=Vec::new();
    let mut people:Vec<_>=dets.iter().filter(|d| d.camera<2 && tx.ids.contains(&d.class_id)).collect();
    people.sort_by(|a,b| b.confidence.total_cmp(&a.confidence));
    let mut count=0;
    for d in people.into_iter().take(48) {
        let Some(k)=tx.ids.iter().position(|id| *id==d.class_id) else {continue};
        let Some(f)=get(d.camera) else {continue};
        let (x,y,w,h)=(d.center_x,d.center_y,d.width,d.height);
        let mut has=false;
        if k==1 {
            if count>=14 {continue;}
            let edge=|v:f32,n:u32| (v.clamp(0.,1.)*n as f32) as usize;
            let (l,r)=(edge(x-w*0.5,f.width),edge(x+w*0.5,f.width));
            let (a,b)=(edge(y-h*0.5,f.height),edge(y+h*0.5,f.height));
            has=crop(f,[l,a,r.saturating_sub(l),b.saturating_sub(a)],[40,80],true,&mut bytes);
            if has {count+=1;}
        }
        rows.push(serde_json::json!([d.camera,k,d.confidence,x,y,w,h,has,f.height]));
    }
    let meta=serde_json::json!({"v":1,"t":elapsed.as_secs_f64(),"capture_us":times,
        "flags":flags,"d":rows});
    let Ok(mut msg)=serde_json::to_vec(&meta) else{return};
    msg.push(b'\n');
    msg.extend_from_slice(&bytes);
    // Loss is preferable to stalling the camera/encoder.
    if let Err(e)=tx.socket.send_to(&msg,&tx.path) {
        static WARN: std::sync::Once=std::sync::Once::new();
        WARN.call_once(|| eprintln!("reco-minimap packet dropped: {e}"));
    }
}
