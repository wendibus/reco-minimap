"""Install the optional Linux sender into a local reco-project/video-stitcher dev checkout."""
from pathlib import Path
import sys

def install(root):
    folder = root / 'crates/reco-core/src/session'
    pose = folder / 'pose.rs'
    code = pose.read_text()
    cli = root / 'crates/reco-cli/src/main.rs'
    main = cli.read_text()
    old = 'use_nvmm: reco_io::source::is_tegra(),'
    new = 'use_nvmm: reco_io::source::is_tegra() && std::env::var_os("RECO_MINIMAP_SOCKET").is_none(),'
    if main.count(old) + main.count(new) != 1:
        raise SystemExit('Unsupported camera selection, no changes')
    dest = folder / 'minimap_tx.rs'
    payload = Path(__file__).with_name('minimap_tx.rs').read_bytes()
    marker = '        if !out.is_empty() {\n            let mapped = match self.map_detections(out) {'
    hook = '        #[cfg(target_os = "linux")]\n        if executed { minimap_tx::send(frames, &out, capture_times_us); }\n'
    decl = '\n#[cfg(target_os = "linux")]\n#[path = "minimap_tx.rs"]\nmod minimap_tx;\n'
    if code.count(marker) != 1 or 'fn run_detection_frames_counted(' not in code:
        raise SystemExit('Unsupported reco-core version, no changes')
    if dest.exists() and dest.read_bytes() != payload:
        raise SystemExit('Existing sender differs, no changes')
    if 'minimap_tx' in code:
        if hook + marker in code and decl in code and dest.exists() and new in main:
            return
        raise SystemExit('Unexpected partial installation, no changes')
    dest.write_bytes(payload)
    cli.write_text(main.replace(old,new))
    pose.write_text(code.replace(marker, hook + marker) + decl)

if __name__ == '__main__':
    install(Path(sys.argv[1]))
