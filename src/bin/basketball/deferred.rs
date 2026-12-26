use reco_minimap::tools::async_ocr::Job;
use std::collections::VecDeque;
#[derive(Default)]
pub(super) struct Backlog {
    jobs: VecDeque<Job>,
    clock: Option<(u32,f64,f64,usize)>,
    pub dropped: usize,
}
impl Backlog {
    pub fn note(&mut self, t:f64, c:Option<u32>) {
        let Some(value)=c else { self.clock=None;return; };
        let (start,n)=match self.clock {
            Some((old,start,last,n)) if value==old && t>last && t-last<=1.25 => (start,n+1),
            _ => (t,1),
        };
        self.clock=Some((value,start,t,n));
    }
    pub fn paused(&self,t:f64)->bool {
        self.clock.is_some_and(|(_,start,last,n)| n>=3 && last-start>=1.5 && (0.0..=1.25).contains(&(t-last)))
    }
    pub fn len(&self)->usize {self.jobs.len()}
    pub fn keep(&mut self, job:Job) {
        let k=job.identity;
        if k.team==reco_minimap::team::Team::Unknown || job.crop.rgb.len()>8192 {return;}
        if self.jobs.iter().rev().take_while(|j|k.observed_at-j.identity.observed_at<6.0)
            .any(|j|j.identity.id==k.id && j.identity.segment==k.segment) {return;}
        if self.jobs.len()>=256 {self.jobs.pop_front();self.dropped+=1;}
        self.jobs.push_back(job);
    }
    pub fn expire(&mut self,t:f64) {
        while self.jobs.front().is_some_and(|j|t-j.identity.observed_at>300.) {
            self.jobs.pop_front();self.dropped+=1;
        }
    }
    pub fn pop(&mut self,n:usize)->Vec<Job>{
        self.jobs.drain(..n.min(self.jobs.len())).collect()
    }
}
#[test]
fn no_catchup_on_missing_clock(){
    let mut b=Backlog::default();
    for i in 0..4 {b.note(i as f64*0.5,Some(300));}
    assert!(b.paused(1.6));
    assert!(!b.paused(3.0));
    b.note(2.,None);
    assert!(!b.paused(2.));
}
