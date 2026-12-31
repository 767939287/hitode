//! Mobile execution/audio gate. Interruption recovery never overrides a pause.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum State {
    Foreground,
    LockedPlayback,
    #[default]
    Background,
    Suspended,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Lifecycle {
    state: State,
    resume_state: State,
    audio_focus: bool,
    overlay_pause: bool,
}

impl Lifecycle {
    pub fn state(&self) -> State {
        self.state
    }
    pub fn foreground(&self) -> bool {
        self.state == State::Foreground
    }
    pub fn paused(&self) -> bool {
        !matches!(self.state, State::Foreground | State::LockedPlayback)
            || !self.audio_focus
            || self.overlay_pause
    }
    /// Scripts running behind the run page have not entered game mode or
    /// requested audio focus yet, so only background/suspension and overlay
    /// pauses stop them.
    pub fn paused_without_audio_focus(&self) -> bool {
        !self.foreground() || self.overlay_pause
    }
    pub fn set_resumed(&mut self, resumed: bool) {
        let state = if resumed {
            State::Foreground
        } else {
            State::Background
        };
        self.set_visible_state(state);
    }
    pub fn set_locked_playback(&mut self) {
        self.set_visible_state(State::LockedPlayback);
    }
    fn set_visible_state(&mut self, state: State) {
        if self.state == State::Suspended {
            self.resume_state = state;
        } else {
            self.state = state;
        }
    }
    pub fn suspend(&mut self) {
        if self.state != State::Suspended {
            self.resume_state = self.state;
            self.state = State::Suspended;
        }
    }
    pub fn resume(&mut self) {
        if self.state == State::Suspended {
            self.state = self.resume_state;
        }
    }
    /// False begins an audio interruption; only an explicit focus grant ends it.
    pub fn set_audio_focus(&mut self, focused: bool) {
        self.audio_focus = focused;
    }
    pub fn set_overlay_pause(&mut self, paused: bool) {
        self.overlay_pause = paused;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lockscreen_playback_does_not_override_pause_focus_or_suspend() {
        let mut life = Lifecycle::default();
        life.set_locked_playback();
        assert!(life.paused());
        life.set_audio_focus(true);
        assert!(!life.paused());
        assert!(!life.foreground());
        assert!(life.paused_without_audio_focus());
        life.set_overlay_pause(true);
        assert!(life.paused());
        life.set_overlay_pause(false);
        life.suspend();
        assert!(life.paused());
        life.set_resumed(false);
        life.resume();
        assert!(life.paused());
    }
    // spec: AND-APP-3, AND-APP-15
    #[test]
    fn every_gate_matches_android_pause_and_audio_policy() {
        for foreground in [false, true] {
            for focused in [false, true] {
                for overlay in [false, true] {
                    let mut lifecycle = Lifecycle::default();
                    assert!(lifecycle.paused());
                    lifecycle.set_resumed(foreground);
                    lifecycle.set_audio_focus(focused);
                    lifecycle.set_overlay_pause(overlay);
                    assert_eq!(lifecycle.paused(), !foreground || !focused || overlay);
                    lifecycle.suspend();
                    assert!(lifecycle.paused());
                    lifecycle.suspend();
                    lifecycle.resume();
                    assert_eq!(lifecycle.foreground(), foreground);
                    assert_eq!(lifecycle.paused(), !foreground || !focused || overlay);
                }
            }
        }
    }
    // spec: AND-APP-15
    #[test]
    fn interruption_recovery_does_not_resume_background_or_overlay() {
        let mut lifecycle = Lifecycle::default();
        lifecycle.set_resumed(true);
        lifecycle.set_audio_focus(true);
        assert!(!lifecycle.paused());
        lifecycle.set_audio_focus(false);
        assert!(lifecycle.paused());
        lifecycle.set_resumed(false);
        lifecycle.set_audio_focus(true);
        assert!(lifecycle.paused());
        lifecycle.set_resumed(true);
        lifecycle.set_overlay_pause(true);
        lifecycle.set_audio_focus(false);
        lifecycle.set_audio_focus(true);
        assert!(lifecycle.paused());
        lifecycle.suspend();
        lifecycle.set_resumed(false);
        assert_eq!(lifecycle.state(), State::Suspended);
        lifecycle.resume();
        assert_eq!(lifecycle.state(), State::Background);
        lifecycle.set_overlay_pause(false);
        assert!(lifecycle.paused());
        lifecycle.set_resumed(true);
        assert!(!lifecycle.paused());
    }
    // spec: AND-APP-3, AND-APP-15, WINE-SES-11
    #[test]
    fn hidden_scripts_run_without_audio_focus_but_pause_in_background() {
        let mut lifecycle = Lifecycle::default();
        assert!(lifecycle.paused_without_audio_focus());
        lifecycle.set_resumed(true);
        assert!(lifecycle.paused());
        assert!(!lifecycle.paused_without_audio_focus());
        lifecycle.set_overlay_pause(true);
        assert!(lifecycle.paused_without_audio_focus());
        lifecycle.set_overlay_pause(false);
        assert!(!lifecycle.paused_without_audio_focus());
        lifecycle.set_resumed(false);
        assert!(lifecycle.paused_without_audio_focus());
        lifecycle.set_resumed(true);
        lifecycle.suspend();
        assert!(lifecycle.paused_without_audio_focus());
        lifecycle.resume();
        assert!(!lifecycle.paused_without_audio_focus());
    }
}
