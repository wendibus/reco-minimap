"""Install the optional camera geometry tap into a local video-stitcher dev checkout."""
from pathlib import Path
import sys

def install(root):
    session=root/'crates/reco-core/src/session'
    files={}
    def change(p,old,new):
        text=files[p] if p in files else p.read_text()
        if text.count(new)==1:return
        if text.count(old)!=1:raise SystemExit(f'Unexpected source structure in {p}: {old[:48]}')
        files[p]=text.replace(old,new)
    def after(path,anchor,add):
        change(path,anchor,anchor+'\n'+add)
    target=session/'view_log.rs'
    code=Path(__file__).with_name('view_log.rs').read_text()
    if target.exists() and target.read_text()!=code:raise SystemExit('Existing view_log.rs differs')
    files[target]=code
    m=session/'mod.rs'
    after(m,'mod run_loop;','mod view_log;')
    after(m,'    pub(crate) frame_count: u64,','    pub(crate) view_log: Option<view_log::Log>,')
    after(m,'            frame_count: 0,','            view_log: None,')
    r=session/'run_loop.rs'
    after(r,'struct QueuedFrame {','    view_source: (u64, Vec<i64>),')
    after(r,'total| QueuedFrame {','                        view_source: (seq, capture.as_ref().map(|c|c.times_us.clone()).unwrap_or_default()),')
    after(r,'        let pan_t0 = Instant::now();','''        if let Some(log)=&mut self.view_log {
            log.pending=Some((item.view_source.0,item.view_source.1,item.elapsed_ms,world.clone()));
        }''')
    change(r,'        let render_res = match frame {','        let view_index=self.frame_count;\n        let render_res = match frame {')
    after(r,'        let render = render_res?;','''        if let Some(log)=&mut self.view_log {
            log.record(view_index,pts_us,pose,render.skipped_render,render.output_delivered);
        }''')
    c=root/'crates/reco-cli/src/camera.rs'
    after(c,'    let summary = helpers::ProgressReporter::new(30);','''    session.start_view_log(capture_fps as f64).map_err(|e|anyhow::anyhow!("view log: {e}"))?;''')
    change(c,'    let (progress, run_result) = capture_result?;','    session.finish_view_log();\n    let (progress, run_result) = capture_result?;')
    for p,s in files.items():p.write_text(s)

if __name__=='__main__': install(Path(sys.argv[1]))
