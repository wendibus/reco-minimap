"""Install the optional FHD break card into a local video-stitcher dev checkout."""
from pathlib import Path
import sys

def install(root):
    folder=root/'crates/reco-io/src/ffmpeg'
    encoder=folder/'encoder.rs'
    target=folder/'sharks_break.rs'
    payload=Path(__file__).with_name('sharks_break.rs').read_bytes()
    marker='        yuv_frame.set_pts(Some(pts));'
    hook='        sharks_break::overlay(yuv_frame);'
    decl='\n#[path = "sharks_break.rs"]\nmod sharks_break;\n'
    s=encoder.read_text()
    pose=root/'crates/reco-core/src/session/pose.rs'
    code=pose.read_text()
    anchor='        let due = self.detection_due(sequence);'
    gate="""
        #[cfg(target_os = "linux")]
        let due = due && {
            use std::sync::OnceLock;
            static PATH: OnceLock<Option<std::ffi::OsString>> = OnceLock::new();
            thread_local! {
                static LAST: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
            }
            let active = PATH.get_or_init(||std::env::var_os("RECO_BREAK_CARD")).as_ref()
                .and_then(|path|std::fs::metadata(path).ok())
                .filter(|m|m.len()==3110400)
                .and_then(|m|m.modified().ok())
                .is_some_and(|t|t.elapsed().is_ok_and(|age|age<Duration::from_millis(1400)));
            !active || LAST.with(|cell| {
                let ready=cell.get().is_none_or(|last|last.elapsed()>=Duration::from_millis(180));
                if ready {cell.set(Some(Instant::now()));}
                ready
            })
        };"""
    if code.count(anchor)!=1 or 'minimap_tx::send' not in code:
        raise SystemExit('Install the matching reco-dev adapter first')
    if 'RECO_BREAK_CARD' in code and gate not in code:
        raise SystemExit('Unexpected existing throttle')
    if target.exists() and target.read_bytes()!=payload:
        raise SystemExit('Existing overlay differs')
    if 'sharks_break' in s:
        if decl in s and marker+'\n'+hook in s and target.exists() and gate in code: return
        raise SystemExit('Partial install')
    if s.count(marker)!=1 or 'fn submit_prepared_yuv_frame(' not in s:
        raise SystemExit('Unsupported encoder revision')
    if gate not in code: pose.write_text(code.replace(anchor,anchor+gate))
    target.write_bytes(payload)
    encoder.write_text(s.replace(marker,marker+'\n'+hook)+decl)

if __name__=='__main__': install(Path(sys.argv[1]))
