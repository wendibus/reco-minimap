
// Optional paired recorder, explicitly registered by reco camera.
type PairHook = Box<dyn Fn(&SourceFrame) + Sync + Send>;
static PAIR_HOOK: std::sync::Mutex<Option<PairHook>> = std::sync::Mutex::new(None);
/// Install or remove the single live capture tap. Callbacks must not wait.
pub fn set_pair_hook(callback: Option<Box<dyn Fn(&SourceFrame) + Sync + Send>>) {
    *PAIR_HOOK.lock().unwrap() = callback;
}
pub(crate) fn offer_pair(frame: &SourceFrame) {
    if let Ok(guard) = PAIR_HOOK.try_lock() {
        if let Some(send) = guard.as_ref() { send(frame); }
    }
}
