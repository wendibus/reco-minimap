"""Install the optional dual JPEG writer in the same local dev checkout."""
from pathlib import Path
import sys

def install(root):
    here=Path(__file__).parent
    core=root/'crates/reco-core/src'
    io=root/'crates/reco-io/src'
    cli=root/'crates/reco-cli/src'
    files={}
    def insert(path,key,extra):
        data=files.get(path) if path in files else path.read_text()
        if key+extra in data:return
        if data.count(key)!=1:raise SystemExit(f'Unsupported version of {path}')
        files[path]=data.replace(key,key+extra)
    def append(path,payload,marker):
        data=path.read_text()
        if payload in data:return
        if marker in data:raise SystemExit(f'Existing changes in {path}')
        files[path]=data+payload
    if 'RECO_MINIMAP_SOCKET' not in (cli/'main.rs').read_text():
        raise SystemExit('Install the reco-dev bridge first')
    append(core/'source.rs',(here/'pair_hook.rs').read_text(),'PAIR_HOOK')
    insert(core/'session/run_loop.rs','        self.validate_source_frame(&frame.images)?;',
           '\n        crate::source::offer_pair(&frame);')
    dest=io/'pair_record.rs'
    code=(here/'pair_record.rs').read_text()
    if dest.exists() and dest.read_text()!=code:raise SystemExit('Existing pair_record.rs differs')
    files[dest]=code
    append(io/'lib.rs','\n#[cfg(all(target_os="linux",feature="gstreamer"))]\npub mod pair_record;\n','mod pair_record;')
    insert(cli/'camera.rs','    let capture_result = helpers::run_capture(&mut session, |session| {',
        '\n        #[cfg(target_os="linux")]\n        let pair_writer = reco_io::pair_record::start();')
    insert(cli/'camera.rs','            helpers::run_capture_source(session, &mut source, frame_limit, interrupted)',
        ';\n        #[cfg(target_os="linux")]\n        reco_io::pair_record::finish(pair_writer);\n        let run_result = run_result')
    for path,text in files.items():path.write_text(text)

if __name__=='__main__':install(Path(sys.argv[1]))
