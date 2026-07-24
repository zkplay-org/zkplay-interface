//! The playback timeline (docs/plans/playback.md PB5) — pure, no DOM.
//!
//! Maps a scrub position to the frame on screen, and advances under
//! play/pause/speed. The shell owns the timeline *chrome* (the scrubber, the
//! play button); this is the logic it drives, so it is host-testable. The game
//! never sees it — the shell hands the game only "draw this frame".

/// Drives which archive frame is visible over match time. `frame_ms` is the
/// ascending per-frame `at_ms` from the container index (docs/ARCHIVE-FORMAT.md).
pub struct Timeline {
    frame_ms: Vec<u64>,
    playhead_ms: f64,
    playing: bool,
    speed: f64,
}

impl Timeline {
    /// Start at t=0, playing, at 1× speed.
    pub fn new(frame_ms: Vec<u64>) -> Self {
        let playing = !frame_ms.is_empty();
        Self {
            frame_ms,
            playhead_ms: 0.0,
            playing,
            speed: 1.0,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.frame_ms.is_empty()
    }

    pub fn frame_count(&self) -> usize {
        self.frame_ms.len()
    }

    /// Match length in ms (the last frame's timestamp; 0 for an empty archive).
    pub fn duration_ms(&self) -> u64 {
        self.frame_ms.last().copied().unwrap_or(0)
    }

    pub fn playhead_ms(&self) -> u64 {
        self.playhead_ms as u64
    }

    pub fn playing(&self) -> bool {
        self.playing
    }

    pub fn speed(&self) -> f64 {
        self.speed
    }

    /// 0.0..=1.0 for a scrubber; 0 when there is no duration.
    pub fn progress(&self) -> f64 {
        let dur = self.duration_ms() as f64;
        if dur <= 0.0 {
            0.0
        } else {
            (self.playhead_ms / dur).clamp(0.0, 1.0)
        }
    }

    /// The frame to show now: the last frame at or before the playhead. `None`
    /// only for an empty archive (before the first frame → frame 0).
    pub fn current_index(&self) -> Option<usize> {
        if self.frame_ms.is_empty() {
            return None;
        }
        let after = self
            .frame_ms
            .partition_point(|t| (*t as f64) <= self.playhead_ms);
        Some(after.saturating_sub(1))
    }

    /// Advance by a real elapsed `dt_ms` (scaled by speed while playing). Returns
    /// `Some(index)` when the visible frame changed — the caller then pushes that
    /// frame — else `None`. Pauses automatically at the end.
    pub fn advance(&mut self, dt_ms: f64) -> Option<usize> {
        let before = self.current_index();
        if self.playing {
            self.playhead_ms += dt_ms.max(0.0) * self.speed;
            let dur = self.duration_ms() as f64;
            if self.playhead_ms >= dur {
                self.playhead_ms = dur;
                self.playing = false;
            }
        }
        let now = self.current_index();
        if now != before {
            now
        } else {
            None
        }
    }

    /// Jump to a match-time position (clamped to the match).
    pub fn seek_ms(&mut self, ms: u64) {
        self.playhead_ms = (ms.min(self.duration_ms())) as f64;
    }

    /// Jump to a fraction of the match (a scrubber drag); clamped to 0..=1.
    pub fn seek_fraction(&mut self, fraction: f64) {
        self.playhead_ms = fraction.clamp(0.0, 1.0) * self.duration_ms() as f64;
    }

    /// Jump to a specific frame.
    pub fn seek_index(&mut self, index: usize) {
        if let Some(&ms) = self.frame_ms.get(index) {
            self.playhead_ms = ms as f64;
        }
    }

    /// Set playback speed (negative clamps to 0 = frozen; the chrome offers
    /// discrete speeds like 0.5/1/2/4).
    pub fn set_speed(&mut self, speed: f64) {
        self.speed = speed.max(0.0);
    }

    /// Play; restart from the top if we were parked at the end.
    pub fn play(&mut self) {
        if self.playhead_ms >= self.duration_ms() as f64 {
            self.playhead_ms = 0.0;
        }
        self.playing = !self.frame_ms.is_empty();
    }

    pub fn pause(&mut self) {
        self.playing = false;
    }

    pub fn toggle(&mut self) {
        if self.playing {
            self.pause();
        } else {
            self.play();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tl() -> Timeline {
        // Frames at 0, 100, 250, 900 ms (duration 900).
        Timeline::new(vec![0, 100, 250, 900])
    }

    #[test]
    fn starts_playing_at_the_first_frame() {
        let t = tl();
        assert!(t.playing());
        assert_eq!(t.current_index(), Some(0));
        assert_eq!(t.duration_ms(), 900);
        assert_eq!(t.speed(), 1.0);
    }

    #[test]
    fn current_index_is_the_last_frame_at_or_before_the_playhead() {
        let mut t = tl();
        t.pause();
        t.seek_ms(0);
        assert_eq!(t.current_index(), Some(0));
        t.seek_ms(99);
        assert_eq!(t.current_index(), Some(0));
        t.seek_ms(100);
        assert_eq!(t.current_index(), Some(1));
        t.seek_ms(500); // past 250 → frame 2
        assert_eq!(t.current_index(), Some(2));
        t.seek_ms(900);
        assert_eq!(t.current_index(), Some(3));
        t.seek_ms(5000); // past the end clamps to the last
        assert_eq!(t.current_index(), Some(3));
    }

    #[test]
    fn advance_reports_only_when_the_frame_changes() {
        let mut t = tl();
        // 50 ms: still on frame 0 → no change.
        assert_eq!(t.advance(50.0), None);
        // +60 ms (=110): crosses into frame 1 → change.
        assert_eq!(t.advance(60.0), Some(1));
        // +50 ms (=160): still frame 1 → none.
        assert_eq!(t.advance(50.0), None);
    }

    #[test]
    fn speed_scales_the_advance() {
        let mut t = tl();
        t.set_speed(4.0);
        // 30 ms real × 4 = 120 ms → into frame 1.
        assert_eq!(t.advance(30.0), Some(1));
        assert_eq!(t.playhead_ms(), 120);
    }

    #[test]
    fn pausing_freezes_the_playhead() {
        let mut t = tl();
        t.pause();
        assert_eq!(t.advance(1000.0), None);
        assert_eq!(t.playhead_ms(), 0);
    }

    #[test]
    fn clamps_and_pauses_at_the_end() {
        let mut t = tl();
        let _ = t.advance(10_000.0);
        assert_eq!(t.playhead_ms(), 900);
        assert!(!t.playing());
        // Play from the end restarts at the top.
        t.play();
        assert!(t.playing());
        assert_eq!(t.playhead_ms(), 0);
    }

    #[test]
    fn seek_fraction_scrubs() {
        let mut t = tl();
        t.pause();
        t.seek_fraction(0.5); // 450 ms → frame 2 (the 250 ms frame, held until 900)
        assert_eq!(t.playhead_ms(), 450);
        assert_eq!(t.current_index(), Some(2));
        t.seek_fraction(2.0); // clamps to end
        assert_eq!(t.playhead_ms(), 900);
    }

    #[test]
    fn empty_archive_has_no_frame() {
        let mut t = Timeline::new(vec![]);
        assert!(t.is_empty());
        assert!(!t.playing());
        assert_eq!(t.current_index(), None);
        assert_eq!(t.advance(100.0), None);
    }
}
