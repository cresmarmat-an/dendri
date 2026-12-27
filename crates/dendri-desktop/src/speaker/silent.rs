use std::sync::mpsc;

use super::{Signal, SpeakingState, VoiceInfo};

/// This system has no voices Dendri can use yet.
pub fn voices() -> Result<Vec<VoiceInfo>, String> {
    Ok(Vec::new())
}

/// No voice here yet: lines are taken and dropped so callers never block.
pub fn play_lines(
    signals: &mpsc::Receiver<Signal>,
    _back: mpsc::Sender<Signal>,
    state: &SpeakingState,
) -> Result<(), String> {
    while signals.recv().is_ok() {
        state.quiet();
    }
    Ok(())
}
