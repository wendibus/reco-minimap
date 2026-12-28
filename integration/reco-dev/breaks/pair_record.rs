//! Optional synchronized MJPEG recorder for the Linux camera command.
use gstreamer as gst;
use gst::prelude::*;
use gstreamer_app::{AppSrc,AppSink};
use reco_core::source::{FrameSet,Nv12Data,set_pair_hook};
use std::{collections::VecDeque, fs::File,io::Write,path::{Path,PathBuf},sync::{Arc,mpsc,atomic::{AtomicU64,Ordering}},time::{Instant,Duration}};
type ResultOf<T> = Result<T,Box<dyn std::error::Error>>;
struct Pair {
    seq:u64, elapsed:u64, pts:Option<i64>, times:Vec<i64>, cameras:[Arc<Nv12Data>;2],
}
struct Compressed {
    seq:u64, elapsed:u64, pts:Option<i64>, times:Vec<i64>, images:[Vec<u8>;2],
}
impl Compressed {
    fn bytes(&self)->usize { self.images[0].len()+self.images[1].len() }
}
struct Jpeg(gst::Pipeline,AppSrc,AppSink);
impl Drop for Jpeg {
    fn drop(&mut self){let _=self.0.set_state(gst::State::Null);}
}
impl Jpeg {
    fn new(w:u32,h:u32,quality:u8)->ResultOf<Self>{
        let codec=if std::env::var_os("RECO_PAIR_SOFTWARE_TEST").is_some(){
            "videoconvert ! video/x-raw,format=I420 ! jpegenc"
        } else {
            "nvvidconv ! video/x-raw(memory:NVMM),format=I420 ! nvjpegenc"
        };
        let desc=format!("appsrc name=input is-live=true format=time do-timestamp=true caps=video/x-raw,format=NV12,width={w},height={h},framerate=30/1 ! {codec} quality={quality} ! appsink name=output sync=false async=false max-buffers=1");
        let p=gst::parse::launch(&desc)?.downcast::<gst::Pipeline>().map_err(|_|"not a pipeline")?;
        let src=p.by_name("input").ok_or("input")?.downcast::<AppSrc>().map_err(|_|"appsrc")?;
        let dst=p.by_name("output").ok_or("output")?.downcast::<AppSink>().map_err(|_|"appsink")?;
        let enc=Self(p,src,dst);
        enc.0.set_state(gst::State::Playing)?;
        Ok(enc)
    }
    fn push(&self, image:&Nv12Data)->ResultOf<()>{
        let (w,h)=image.size();
        let (w,h)=(w as usize,h as usize);
        let mut bytes=Vec::with_capacity(w*h*3/2);
        for (src,stride,rows) in [(image.y_plane(),image.y_stride(),h),(image.uv_plane(),image.uv_stride(),h/2)] {
            if stride==w { bytes.extend_from_slice(&src[..w*rows]); }
            else {for row in 0..rows {bytes.extend_from_slice(&src[row*stride..row*stride+w]);}}
        }
        self.1.push_buffer(gst::Buffer::from_mut_slice(bytes))?;
        Ok(())
    }
    fn pull(&self)->ResultOf<Vec<u8>>{
        let sample=self.2.try_pull_sample(gst::ClockTime::from_seconds(2)).ok_or("JPEG timeout")?;
        let data=sample.buffer().ok_or("no buffer")?.map_readable()?;
        let bytes=data.as_slice();
        if !bytes.starts_with(&[255,216]) || !bytes.ends_with(&[255,217]) {return Err("invalid JPEG".into());}
        Ok(bytes.to_vec())
    }
}
struct Files { left:File,right:File,index:File,offset:[u64;2] }
impl Files {
    fn write(&mut self,p:Compressed)->ResultOf<()>{
        let sizes=p.images.each_ref().map(Vec::len);
        self.left.write_all(&p.images[0])?;
        self.right.write_all(&p.images[1])?;
        writeln!(self.index,"{}",serde_json::json!({"seq":p.seq,"elapsed_us":p.elapsed,"pts_us":p.pts,
            "capture_us":p.times,"offset":self.offset,"bytes":sizes}))?;
        for (off,n) in self.offset.iter_mut().zip(sizes){ *off+=n as u64; }
        Ok(())
    }
}
fn mode(path:&Path)->String{
    std::fs::metadata(path).ok().and_then(|m|m.modified().ok())
        .filter(|t|t.elapsed().is_ok_and(|age|age<Duration::from_secs(2)))
        .and_then(|_|std::fs::read_to_string(path).ok()).unwrap_or_default()
}
fn run(dir:PathBuf,control:PathBuf,rx:mpsc::Receiver<Pair>)->ResultOf<()>{
    gst::init()?;
    std::fs::create_dir(&dir)?;
    let mut files=Files{left:File::create_new(dir.join("left.mjpg"))?,right:File::create_new(dir.join("right.mjpg"))?,
        index:File::create_new(dir.join("pairs.jsonl"))?,offset:[0,0]};
    let quality=std::env::var("RECO_PAIR_QUALITY").ok().and_then(|v|v.parse::<u8>().ok()).unwrap_or(85).min(100);
    let mut enc=None;
    let mut ring:VecDeque<Compressed>=VecDeque::new();
    let mut used=0usize;
    let mut check=0;
    let mut prev=String::new();
    let mut last_low=None;
    for pair in rx {
        let state=mode(&control);
        if state!=prev {eprintln!("pair recorder: {}",if state.is_empty(){"record (fallback)"}else{&state});prev=state.clone();}
        if state=="pause" {ring.clear();used=0;continue;}
        if pair.elapsed>=check {
            check=pair.elapsed+3_000_000;
            let out=std::process::Command::new("df").arg("-Pk").arg("--").arg(&dir).output()?;
            let free=std::str::from_utf8(&out.stdout)?.lines().last().and_then(|s|s.split_whitespace().nth(3))
                .and_then(|s|s.parse::<u64>().ok()).ok_or("cannot check free disk space")?;
            if free<16*1024*1024 {return Err("16 GiB disk reserve reached".into());}
        }
        if state=="low" && last_low.is_some_and(|at|pair.elapsed.saturating_sub(at)<200_000){continue;}
        if state=="low" {last_low=Some(pair.elapsed);}
        let dims=pair.cameras[0].size();
        if pair.cameras[1].size()!=dims || dims.0%4!=0 || dims.1%2!=0{return Err("unsupported image dimensions".into());}
        if enc.is_none(){
            enc=Some((dims,Jpeg::new(dims.0,dims.1,quality)?,Jpeg::new(dims.0,dims.1,quality)?));
        }
        let (size,a,b)=enc.as_ref().unwrap();
        if *size!=dims{return Err("camera size changed".into());}
        a.push(&pair.cameras[0])?;
        b.push(&pair.cameras[1])?;
        drop(pair.cameras);
        let p=Compressed{seq:pair.seq,elapsed:pair.elapsed,pts:pair.pts,times:pair.times,images:[a.pull()?,b.pull()?]};
        if state=="hold" {
            used+=p.bytes();
            ring.push_back(p);
            while ring.front().is_some_and(|f|pair.elapsed.saturating_sub(f.elapsed)>3_000_000 || used>160*1024*1024){
                used-=ring.pop_front().unwrap().bytes();
            }
        } else {
            while let Some(old)=ring.pop_front(){files.write(old)?;}
            used=0;
            files.write(p)?;
        }
    }
    files.left.sync_data()?;files.right.sync_data()?;files.index.sync_data()?;
    Ok(())
}
/// Keeps the writer alive until capture ends.
pub struct Guard(std::thread::JoinHandle<()>);
/// Shut down after the last camera frame.
pub fn finish(guard:Option<Guard>){
    if let Some(g)=guard {set_pair_hook(None);let _=g.0.join();}
}
/// Activate only with an explicit destination. Never overwrite an existing game.
pub fn start()->Option<Guard>{
    let dir=PathBuf::from(std::env::var_os("RECO_PAIR_DIR")?);
    let control=PathBuf::from(std::env::var_os("RECO_PAIR_CONTROL").unwrap_or_default());
    let (tx,rx)=mpsc::sync_channel(2);
    let worker=std::thread::spawn(move || {
        if let Err(e)=run(dir,control,rx){eprintln!("Pair recording stopped: {e}");}
    });
    let count=AtomicU64::new(0);
    let dropped=AtomicU64::new(0);
    let start=Instant::now();
    set_pair_hook(Some(Box::new(move |f| {
        let seq=count.fetch_add(1,Ordering::Relaxed);
        let FrameSet::Nv12(cams)=&f.images else {
            if seq==0 {eprintln!("Pair recorder requires host NV12");}
            return;
        };
        if cams.len()!=2 {return;}
        let pair=Pair{seq,elapsed:start.elapsed().as_micros() as u64,pts:f.pts_us,
            times:f.capture.as_ref().map(|c|c.times_us.clone()).unwrap_or_default(),
            cameras:[cams[0].clone(),cams[1].clone()]};
        if let Err(mpsc::TrySendError::Full(_))=tx.try_send(pair){
            let total=dropped.fetch_add(1,Ordering::Relaxed)+1;
            if total%100==1 {eprintln!("pair recorder dropped {total} pairs");}
        }
    })));
    Some(Guard(worker))
}
