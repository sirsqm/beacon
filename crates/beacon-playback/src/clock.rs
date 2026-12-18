//! Wall-clock playback timing.

use std::time::{Duration, Instant};

use beacon_core::{Frame, FrameRate, TimeRange};

/// A resolved playback position.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlaybackPosition {
    /// Frame that should be displayed.
    pub frame: Frame,
    /// Whether playback is still running.
    pub playing: bool,
}

/// A monotonic playback clock anchored to a wall-clock instant.
#[derive(Clone, Copy, Debug)]
pub struct PlaybackClock {
    frame_rate: FrameRate,
    range: TimeRange,
    start_frame: Frame,
    started_at: Instant,
    looping: bool,
    playing: bool,
}

impl PlaybackClock {
    /// Creates a stopped clock for a frame rate.
    #[must_use]
    pub fn new(frame_rate: FrameRate) -> Self {
        Self {
            frame_rate,
            range: TimeRange::new(Frame::ZERO, Frame::ZERO),
            start_frame: Frame::ZERO,
            started_at: Instant::now(),
            looping: false,
            playing: false,
        }
    }

    /// Returns the playback frame rate.
    #[must_use]
    pub const fn frame_rate(&self) -> FrameRate {
        self.frame_rate
    }

    /// Returns whether the clock is running.
    #[must_use]
    pub const fn is_playing(&self) -> bool {
        self.playing
    }

    /// Starts playback at `frame` inside `range`.
    pub fn start(&mut self, frame: Frame, range: TimeRange, looping: bool, now: Instant) {
        let start = range.start();
        let end = range.end();
        let frame = if end <= start {
            start
        } else {
            frame.clamp(start, end.saturating_sub(Frame::new(1)))
        };
        self.range = range;
        self.start_frame = frame;
        self.started_at = now;
        self.looping = looping;
        self.playing = end > start;
    }

    /// Stops the clock and returns the current frame.
    pub fn stop(&mut self, now: Instant) -> Frame {
        let frame = self.position(now).frame;
        self.playing = false;
        self.start_frame = frame;
        frame
    }

    /// Re-anchors the clock at a new frame without stopping it.
    pub fn seek(&mut self, frame: Frame, now: Instant) {
        self.start_frame = frame.clamp(self.range.start(), self.range.end());
        self.started_at = now;
    }

    /// Updates the looping flag for the next wrap.
    pub fn set_looping(&mut self, looping: bool) {
        self.looping = looping;
    }

    /// Resolves the frame at a wall-clock instant.
    #[must_use]
    pub fn position(&self, now: Instant) -> PlaybackPosition {
        if !self.playing {
            return PlaybackPosition {
                frame: self.start_frame,
                playing: false,
            };
        }
        let elapsed = now.saturating_duration_since(self.started_at);
        let elapsed_frames = (elapsed.as_secs_f64() * self.frame_rate.fps()).floor() as u64;
        let target = self.start_frame.saturating_add(Frame::new(elapsed_frames));
        let end = self.range.end();
        if target < end {
            PlaybackPosition {
                frame: target,
                playing: true,
            }
        } else if self.looping && end > self.range.start() {
            let span = end.get().saturating_sub(self.range.start().get());
            let offset = target.get().saturating_sub(self.range.start().get()) % span.max(1);
            PlaybackPosition {
                frame: self.range.start().saturating_add(Frame::new(offset)),
                playing: true,
            }
        } else {
            PlaybackPosition {
                frame: end,
                playing: false,
            }
        }
    }

    /// Resolves the frame at the current instant.
    #[must_use]
    pub fn current(&self) -> PlaybackPosition {
        self.position(Instant::now())
    }

    /// Returns the elapsed duration since the anchor.
    #[must_use]
    pub fn elapsed(&self, now: Instant) -> Duration {
        now.saturating_duration_since(self.started_at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_advances_at_the_project_rate() {
        let mut clock = PlaybackClock::new(FrameRate::fps_30());
        let now = Instant::now();
        clock.start(
            Frame::ZERO,
            TimeRange::new(Frame::ZERO, Frame::new(300)),
            false,
            now,
        );
        let position = clock.position(now + Duration::from_millis(500));
        assert_eq!(position.frame, Frame::new(15));
        assert!(position.playing);
    }

    #[test]
    fn clock_stops_at_the_end_or_loops() {
        let mut clock = PlaybackClock::new(FrameRate::fps_30());
        let now = Instant::now();
        clock.start(
            Frame::ZERO,
            TimeRange::new(Frame::ZERO, Frame::new(30)),
            false,
            now,
        );
        let end = clock.position(now + Duration::from_secs(2));
        assert_eq!(end.frame, Frame::new(30));
        assert!(!end.playing);

        clock.start(
            Frame::ZERO,
            TimeRange::new(Frame::ZERO, Frame::new(30)),
            true,
            now,
        );
        let looped = clock.position(now + Duration::from_secs(2));
        assert!(looped.playing);
        assert_eq!(looped.frame, Frame::new(0));
    }

    #[test]
    fn stop_freezes_the_current_frame() {
        let mut clock = PlaybackClock::new(FrameRate::fps_30());
        let now = Instant::now();
        clock.start(
            Frame::ZERO,
            TimeRange::new(Frame::ZERO, Frame::new(300)),
            false,
            now,
        );
        let stopped = clock.stop(now + Duration::from_millis(500));
        assert_eq!(stopped, Frame::new(15));
        assert!(!clock.is_playing());
        assert_eq!(
            clock.position(now + Duration::from_secs(1)).frame,
            Frame::new(15)
        );
    }

    #[test]
    fn seek_reanchors_the_clock() {
        let mut clock = PlaybackClock::new(FrameRate::fps_30());
        let now = Instant::now();
        clock.start(
            Frame::ZERO,
            TimeRange::new(Frame::ZERO, Frame::new(300)),
            false,
            now,
        );
        clock.seek(Frame::new(100), now + Duration::from_secs(1));
        assert_eq!(
            clock.position(now + Duration::from_millis(1500)).frame,
            Frame::new(115)
        );
    }
}
