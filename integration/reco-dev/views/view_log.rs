//! Camera geometry log, independent of optional output sinks.
use super::Session;
use crate::detect::tracker::WorldState;
use crate::geometry::RenderPose;
use serde_json::{Value,json};
use std::io::{BufWriter,Write};
use std::sync::mpsc::{sync_channel,SyncSender};
use std::thread::JoinHandle;

struct Row {
    index:u64, pts:Option<i64>, pose:RenderPose, skipped:bool, delivered:bool,
    input:(u64,Vec<i64>,f64,WorldState),
}
pub(super) struct Log {
    pub(super) pending:Option<(u64,Vec<i64>,f64,WorldState)>,
    sender:SyncSender<Row>, worker:JoinHandle<std::io::Result<()>>, dropped:u64,
}
impl Log {
    pub(super) fn record(&mut self,index:u64,pts:Option<i64>,pose:RenderPose,skipped:bool,delivered:bool) {
        let Some(input)=self.pending.take() else{return};
        if self.sender.try_send(Row{index,pts,pose,skipped,delivered,input}).is_err(){
            self.dropped+=1;
            if self.dropped==1 {eprintln!("View log congested or unavailable. Check frame indices.");}
        }
    }
}
impl Session {
    /// Enable logging for a new file, using two camera-specific court calibrations.
    pub fn start_view_log(&mut self,fps:f64)->Result<(),Box<dyn std::error::Error>> {
        let Some(path)=std::env::var_os("RECO_VIEW_LOG") else{return Ok(())};
        if self.has_output_chart_override() || !fps.is_finite() || fps<=0.0 {
            return Err("view log requires perspective rendering with a positive frame rate".into());
        }
        let cal=self.calibration();
        let mut anchors=Vec::new();
        let mut courts=Vec::new();
        for (camera,env) in ["RECO_COURT_LEFT","RECO_COURT_RIGHT"].iter().enumerate(){
            let mut doc:Value=serde_json::from_slice(&std::fs::read(std::env::var(env)?)?)?;
            if let Some(o)=doc.as_object_mut(){o.remove("video");}
            for p in doc["points"].as_array().ok_or("missing court points")? {
                let uv=[p["pano"][0].as_f64().ok_or("bad u")? as f32,p["pano"][1].as_f64().ok_or("bad v")? as f32];
                let dir=cal.map_source_point(camera,uv).map_err(|_|"unprojectable court point")?;
                let r=cal.virtual_camera().yaw_pitch_to_direction(dir.yaw,dir.pitch);
                anchors.push(json!({"camera":camera,"uv":uv,"court":p["court"],"ray":[r.x,r.y,r.z]}));
            }
            courts.push(doc);
        }
        let header=json!({"version":1,"projection":"perspective","fps":fps,"size":self.delivery_dims(),
            "viewport":self.output_dims(),"rig":cal,"courts":courts,"anchors":anchors});
        let mut out=BufWriter::new(std::fs::File::create_new(path)?);
        writeln!(out,"{header}")?;
        out.flush()?;
        let (sender,rx)=sync_channel::<Row>(120);
        let worker=std::thread::Builder::new().name("view-log".into()).spawn(move || {
            for row in rx {
                let (seq,times,ms,world)=row.input;
                let v=json!({"frame":row.index,"source":seq,"capture_us":times,"pts_us":row.pts,
                    "elapsed_ms":ms,"yaw":row.pose.yaw,"pitch":row.pose.pitch,"vfov":row.pose.render_fov(),
                    "skipped":row.skipped,"delivered":row.delivered,"ball":world.ball,"players":world.players});
                writeln!(out,"{v}")?;
                if row.index%30==0 {out.flush()?;}
            }
            out.flush()
        })?;
        self.view_log=Some(Log{pending:None,sender,worker,dropped:0});
        Ok(())
    }
    /// Drain the bounded queue after capture.
    pub fn finish_view_log(&mut self){
        if let Some(log)=self.view_log.take(){
            drop(log.sender);
            if !matches!(log.worker.join(),Ok(Ok(()))){eprintln!("View log write failed");}
            if log.dropped>0 {eprintln!("View log dropped {} rows",log.dropped);}
        }
    }
}
