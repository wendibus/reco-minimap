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

// Only independently repeated readings can contribute to offline line-up votes.
// Never change a track, an explicit correction or an awarded basket.
pub(super) fn restore(frames:&mut [serde_json::Value])->usize {
    use std::collections::BTreeMap;
    let mut groups=BTreeMap::new();
    for frame in frames.iter() {
        for e in frame["events"].as_array().into_iter().flatten().filter(|e|e["type"]=="deferred_ocr") {
            if !e["confidence"].as_f64().is_some_and(|c|(0.9..=1.0).contains(&c)) {continue;}
            if let (Some(t),Some(id),Some(seg),Some(team @ ("home"|"away")),Some(n))=
                (e["observed_at"].as_f64(),e["id"].as_u64(),e["segment"].as_u64(),e["team"].as_str(),e["number"].as_u64()) {
                if n<100 {groups.entry((id,seg,team.to_owned())).or_insert_with(Vec::new).push((t,n));}
            }
        }
    }
    let mut used=0;
    for ((id,seg,team),obs) in groups {
        let n=obs[0].1;
        if obs.iter().any(|o|o.1!=n) || !obs.iter().any(|o|(o.0-obs[0].0).abs()>=2.) {continue;}
        for (t,_) in obs {
            let idx=frames.partition_point(|f| f["t"].as_f64().unwrap_or(-1.)<t-0.0006);
            let Some(frame)=frames.get_mut(idx) else {continue};
            if !frame["t"].as_f64().is_some_and(|at|(at-t).abs()<=0.0006) {continue;}
            let Some(players)=frame["players"].as_array() else {continue};
            if players.iter().any(|p|p["team"].as_str()==Some(team.as_str()) &&
                (p["jersey"].as_u64()==Some(n) || p["identity"]["player"]["number"].as_u64()==Some(n))) {continue;}
            let Some(p)=players.iter().find(|p|p["id"].as_u64()==Some(id) && p["segment"].as_u64()==Some(seg)
                && p["team"].as_str()==Some(team.as_str()) && p["identity"]["status"]=="unknown"
                && p["state"]=="visible" && p["jersey"].is_null()) else {continue};
            let read=serde_json::json!({"x":p["x"],"y":p["y"],"team":team,"number":n,"source":"deferred_ocr"});
            if frame["reads"].is_null(){frame["reads"]=serde_json::json!([]);}
            if let Some(reads)=frame["reads"].as_array_mut(){reads.push(read);used+=1;}
        }
    }
    used
}

#[test]
fn historical_votes_skip_reused_slots(){
    use serde_json::json;
    let mut frames=vec![];
    for (t,segment) in [(0,2),(6,2),(12,3)] {
        frames.push(json!({"t":t,"players":[{"id":1,"segment":segment,"team":"home","state":"visible",
            "identity":{"status":"unknown"},"x":4,"y":3}]}));
    }
    let events:Vec<_>=[0,6,12].iter().map(|t|json!({"type":"deferred_ocr","id":1,"segment":2,"team":"home",
        "observed_at":t,"number":7,"confidence":0.97})).collect();
    frames.push(json!({"t":30,"events":events}));
    assert_eq!(restore(&mut frames),2);
    assert!(frames[2]["reads"].is_null());
}
