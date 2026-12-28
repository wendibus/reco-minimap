// Opt-in break card. No file I/O or waiting for the producer on the encoding thread.
use super::{VideoFrame,Pixel,copy_plane_strided};
use std::sync::{Arc,OnceLock,RwLock};
use std::time::{Duration,Instant};
type Card=Arc<RwLock<Option<(Instant,Arc<Vec<u8>>)>>>;
const Y:usize=1920*1080;
pub(super) fn overlay(frame:&mut VideoFrame) {
    if frame.width()!=1920 || frame.height()!=1080 ||
       !matches!(frame.format(),Pixel::YUV420P | Pixel::NV12) {return;}
    static CARD:OnceLock<Option<Card>>=OnceLock::new();
    let Some(slot)=CARD.get_or_init(||{
        let path=std::env::var_os("RECO_BREAK_CARD")?;
        let cache:Card=Arc::new(RwLock::new(None));
        let out=cache.clone();
        std::thread::Builder::new().name("break-card".into()).spawn(move || {
            let mut last=None;
            loop {
                let stamp=std::fs::metadata(&path).ok().filter(|m|m.is_file() && m.len()==(Y*3/2) as u64)
                    .and_then(|m|m.modified().ok())
                    .filter(|t|t.elapsed().is_ok_and(|age|age<Duration::from_millis(1400)));
                if last!=stamp {
                    let next=stamp.and_then(|_|std::fs::read(&path).ok())
                        .filter(|b|b.len()==Y*3/2).map(|b|(Instant::now(),Arc::new(b)));
                    if let Ok(mut g)=out.write(){*g=next;}
                    last=stamp;
                }
                std::thread::sleep(Duration::from_millis(60));
            }
        }).ok()?;
        Some(cache)
    }) else {return};
    let Some((at,data))=slot.try_read().ok().and_then(|g|g.clone()) else {return};
    if at.elapsed()>Duration::from_millis(1500){return;}
    let stride=frame.stride(0);
    copy_plane_strided(frame.data_mut(0),stride,&data[..Y],1920,1080);
    if frame.format()==Pixel::YUV420P {
        for p in 1..=2 {
            let stride=frame.stride(p);
            let start=Y+(p-1)*Y/4;
            copy_plane_strided(frame.data_mut(p),stride,&data[start..start+Y/4],960,540);
        }
    } else {
        let stride=frame.stride(1);
        for (j,row) in frame.data_mut(1).chunks_exact_mut(stride).take(540).enumerate(){
            for i in 0..960 {
                row[2*i]=data[Y+j*960+i];
                row[2*i+1]=data[Y+Y/4+j*960+i];
            }
        }
    }
}
