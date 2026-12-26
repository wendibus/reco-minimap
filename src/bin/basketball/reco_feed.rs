//! Linux datagrams from reco camera. Both image spaces occupy half of a virtual canvas.
use super::{Class, Det, Frame};
use reco_minimap::{geom::{HomographyProjector, Projector, Vec2}, tracker::BBox};
use serde_json::Value;

#[derive(Clone,Copy)]
pub(super) struct Dual(pub HomographyProjector, pub Option<HomographyProjector>);
impl Projector for Dual {
    fn to_court(&self,u:f32,v:f32)->Option<Vec2>{
        match self.1 {
            None => self.0.to_court(u,v),
            Some(r) if u >= 0.5 => r.to_court(u*2.-1.,v),
            Some(_) => self.0.to_court(u*2.,v),
        }
    }
}

pub(super) struct Batch {
    pub t:f64, pub flags:u64, pub dets:Vec<Det>,
    crops:Vec<(Det,Frame,f32)>,
}
impl Batch {
    pub fn crop(&self,b:&BBox)->Option<(&Frame,f32)> {
        self.crops.iter().find(|(d,_,_)| (d.cx,d.cy,d.w,d.h)==(b.cx,b.cy,b.w,b.h))
            .map(|(_,f,h)|(f,*h))
    }
}

fn decode(data:&[u8], proj:Dual)->Option<(Frame,Batch)>{
    let split=data.iter().position(|&b| b==10)?;
    let v:Value=serde_json::from_slice(data.get(..split)?).ok()?;
    if v["v"]!=1 {return None;}
    let mut bytes=data.get(split+1..)?;
    fn take<'a>(bytes:&mut &'a [u8], n:usize)->Option<&'a [u8]> {
        let data=*bytes;
        *bytes=data.get(n..)?;
        data.get(..n)
    }
    let flags=v["flags"].as_u64()?;
    let mut frame=Frame{w:320,h:128,rgb:vec![0;320*128*3]};
    for (bit,w,h,top) in [(1u64,320usize,96usize,0usize),(2,96,32,96)] {
        if flags&bit!=0 {
            for y in top..top+h {
                for (i,&l) in take(&mut bytes,w)?.iter().enumerate(){
                    let k=3*(y*320+i);
                    frame.rgb[k..k+3].fill(l);
                }
            }
        }
    }
    let mut batch=Batch{t:v["t"].as_f64()?,flags,dets:Vec::new(),crops:Vec::new()};
    let mut seen:Vec<(u64,Class,Vec2,bool)>=Vec::new();
    for row in v["d"].as_array()? {
        let cam=row[0].as_u64()?;
        if cam>1 {return None;}
        let class=match row[1].as_u64()? {0=>Class::Ball,1=>Class::Player,2=>Class::Referee,_=>return None};
        let val=|i:usize|row[i].as_f64().filter(|x|(0.0..=1.0).contains(x)).map(|x|x as f32);
        let mut d=Det::new(class,val(2)?,(cam as f32+val(3)?.min(0.999999))*0.5,val(4)?,val(5)?*0.5,val(6)?);
        let crop=if row[7].as_bool()? {Some(Frame{w:40,h:80,rgb:take(&mut bytes,9600)?.to_vec()})} else {None};
        let (u,v)=d.foot();
        let Some(pos)=proj.to_court(u,v) else {continue};
        // Confidence-sorted input. Match each player only once across cameras.
        if let Some(old)=seen.iter_mut().filter(|s|s.0!=cam && s.1==class && !s.3)
            .min_by(|a,b| (pos.x-a.2.x).hypot(pos.y-a.2.y).total_cmp(&(pos.x-b.2.x).hypot(pos.y-b.2.y))) {
            if (pos.x-old.2.x).hypot(pos.y-old.2.y)<0.48 {old.3=true;continue;}
        }
        seen.push((cam,class,pos,false));
        if let Some(img)=crop {
            let full=Det::new(class,d.conf,0.5,0.5,1.,1.);
            d.color=img.torso_color_in(&full,(0.18,0.46));
            batch.crops.push((d,img,row[8].as_u64()? as f32*d.h));
        }
        batch.dets.push(d);
    }
    if !bytes.is_empty(){return None;}
    Some((frame,batch))
}

#[cfg(unix)]
pub(super) fn listen(path:&str, proj:Dual, latest:std::sync::Arc<super::Latest>){
    use std::{os::unix::net::UnixDatagram, sync::atomic::Ordering, time::Instant};
    let sock=UnixDatagram::bind(path).unwrap_or_else(|e|super::fail(format!("{path}: {e}")));
    std::thread::spawn(move || {
        let mut buf=vec![0u8;200000];
        while let Ok(n)=sock.recv(&mut buf){
            let now=Instant::now();
            let Some((frame,batch))=decode(&buf[..n],proj) else {continue};
            let mut slot=latest.slot.lock().unwrap();
            if slot.replace((now,frame,Some(batch))).is_some(){
                latest.dropped.fetch_add(1,Ordering::Relaxed);
            }
            latest.cv.notify_one();
        }
        latest.eof.store(true,Ordering::SeqCst);
        latest.cv.notify_all();
    });
}

#[cfg(not(unix))]
pub(super) fn listen(_: &str,_: Dual,_:std::sync::Arc<super::Latest>){
    super::fail::<()>("--reco-feed requires Unix");
}

// Keep the existing batch shot reader off both the capture and tracking threads.
use reco_minimap::scoreboard::shot::{ShotCfg,ShotReader};
use std::sync::mpsc::{sync_channel,SyncSender,Receiver};
pub(super) struct Shot {
    tx:SyncSender<(f64,Vec<u8>)>,
    rx:Receiver<(f64,Option<u32>)>,
    region:[usize;4],
    last:Option<(f64,Option<u32>)>,
}
impl Shot {
    pub fn new(cfg:ShotCfg, dims:[u32;2])->Self {
        let region=ShotReader::new(&cfg,dims,320,128).region();
        let (tx,work)=sync_channel::<(f64,Vec<u8>)>(2);
        let (results,rx)=sync_channel(1);
        std::thread::spawn(move || {
            let mut queue=std::collections::VecDeque::new();
            let mut last_fit=f64::NEG_INFINITY;
            let mut last=f64::NEG_INFINITY;
            while let Ok((t,rgb))=work.recv() {
                if t-last < 0.12 {continue;}
                if t-last>1.5 {queue.clear();}
                last=t;
                queue.push_back((t,rgb));
                if queue.len()>96 {queue.pop_front();}
                if queue.len()<60 || t-last_fit<1.0 {continue;}
                last_fit=t;
                let mut reader=ShotReader::new(&cfg,dims,320,128);
                for (time,image) in &queue { reader.push(*time,image); }
                let value=reader.finish().and_then(|c|c.at(t));
                let _=results.try_send((t,value));
            }
        });
        Self{tx,rx,region,last:None}
    }
    pub fn push(&mut self,t:f64,frame:&Frame)->Option<(f64,Option<u32>)>{
        let [x,y,w,h]=self.region;
        if x+w>frame.w || y+h>frame.h {return None;}
        let mut pixels=Vec::with_capacity(w*h*3);
        for j in y..y+h {
            let i=(j*frame.w+x)*3;
            pixels.extend_from_slice(&frame.rgb[i..i+3*w]);
        }
        let _=self.tx.try_send((t,pixels));
        if let Ok(result)=self.rx.try_recv() {self.last=Some(result);}
        self.last.filter(|(at,_)| t-at<=1.5)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn packet_and_truncation() {
        let p=HomographyProjector::calibrate(
            &[Vec2::new(0.,0.),Vec2::new(1.,0.),Vec2::new(1.,1.),Vec2::new(0.,1.)],
            &[Vec2::new(0.,0.),Vec2::new(28.,0.),Vec2::new(28.,15.),Vec2::new(0.,15.)]).unwrap();
        let project=Dual(p,Some(p));
        let mut msg=br#"{"v":1,"flags":3,"t":1,"d":[[0,1,0.9,0.4,0.4,0.1,0.2,true,1080],[1,1,0.8,0.4,0.4,0.1,0.2,false,1080],[1,0,0.9,0.8,0.2,0.01,0.01,false,1080]]}"#.to_vec();
        msg.push(10);
        msg.resize(msg.len()+320*96+96*32+9600,120);
        let (f,b)=decode(&msg,project).unwrap();
        assert_eq!(b.dets.len(),2);
        assert_eq!(b.crops.len(),1);
        assert_eq!(f.rgb[320*96*3],120);
        msg.pop();
        assert!(decode(&msg,project).is_none());
    }
}
