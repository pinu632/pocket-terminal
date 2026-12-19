use std::time::Instant;

/// Scrollback position in rows, retaining fractional rows for GPU translation.
pub struct SmoothScroll {
    position: f64,
    target: f64,
    applied_offset: usize,
    last_update: Instant,
}

impl SmoothScroll {
    pub fn new(now: Instant) -> Self {
        Self {
            position: 0.0,
            target: 0.0,
            applied_offset: 0,
            last_update: now,
        }
    }

    pub fn reset(&mut self, offset: usize, now: Instant) {
        self.position = offset as f64;
        self.target = self.position;
        self.applied_offset = offset;
        self.last_update = now;
    }

    /// Preserve the viewed text when incoming output moves the history offset.
    pub fn synchronize(&mut self, offset: usize, history: usize) {
        let shift = offset as f64 - self.applied_offset as f64;
        self.position = (self.position + shift).clamp(0.0, history as f64);
        self.target = (self.target + shift).clamp(0.0, history as f64);
        self.applied_offset = offset;
    }

    pub fn add_lines(&mut self, delta: f64, history: usize, now: Instant) {
        self.advance(now);
        if delta.is_finite() {
            self.target = (self.target + delta).clamp(0.0, history as f64);
        }
    }

    pub fn advance(&mut self, now: Instant) {
        let elapsed = now
            .saturating_duration_since(self.last_update)
            .as_secs_f64();
        self.last_update = now;
        // Time-based easing behaves the same on 60 Hz and high-refresh displays.
        self.position += (self.target - self.position) * (1.0 - (-elapsed / 0.045).exp());
        if (self.target - self.position).abs() < 0.002 {
            self.position = self.target;
        }
    }

    pub fn is_animating(&self) -> bool {
        self.position != self.target
    }

    /// The grid uses whole rows; translate its ceiling viewport up by the remainder.
    pub fn viewport(&self) -> (usize, f32) {
        let offset = self.position.ceil() as usize;
        (offset, (self.position - offset as f64) as f32)
    }

    pub fn applied(&mut self, offset: usize) {
        self.applied_offset = offset;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn wheel_steps_have_fractional_intermediate_frames_and_settle() {
        let start = Instant::now();
        let mut scroll = SmoothScroll::new(start);
        scroll.add_lines(3.0, 100, start);
        scroll.advance(start + Duration::from_millis(16));
        let (offset, translation) = scroll.viewport();
        assert!(offset > 0 && offset < 3);
        assert!(translation > -1.0 && translation < 0.0);
        assert!(scroll.is_animating());
        scroll.advance(start + Duration::from_secs(1));
        assert_eq!(scroll.viewport(), (3, 0.0));
        assert!(!scroll.is_animating());
    }

    #[test]
    fn retains_small_deltas_and_clamps_without_boundary_debt() {
        let start = Instant::now();
        let mut scroll = SmoothScroll::new(start);
        scroll.add_lines(-50.0, 10, start);
        scroll.add_lines(0.1, 10, start);
        scroll.advance(start + Duration::from_secs(1));
        let (offset, translation) = scroll.viewport();
        assert_eq!(offset, 1);
        assert!((translation + 0.9).abs() < 0.001);
        scroll.add_lines(500.0, 10, start + Duration::from_secs(1));
        scroll.advance(start + Duration::from_secs(2));
        assert_eq!(scroll.viewport(), (10, 0.0));
        scroll.add_lines(-1.0, 10, start + Duration::from_secs(2));
        scroll.advance(start + Duration::from_secs(3));
        assert_eq!(scroll.viewport(), (9, 0.0));
    }

    #[test]
    fn preserves_anchor_on_output_and_cancels_on_keyboard_reset() {
        let start = Instant::now();
        let mut scroll = SmoothScroll::new(start);
        scroll.reset(5, start);
        scroll.synchronize(8, 100);
        assert_eq!(scroll.viewport(), (8, 0.0));
        scroll.add_lines(3.0, 100, start);
        scroll.reset(0, start);
        scroll.advance(start + Duration::from_secs(1));
        assert_eq!(scroll.viewport(), (0, 0.0));
        assert!(!scroll.is_animating());
    }

    #[test]
    fn easing_is_independent_of_frame_rate() {
        let start = Instant::now();
        let mut slow = SmoothScroll::new(start);
        let mut fast = SmoothScroll::new(start);
        slow.add_lines(20.0, 100, start);
        fast.add_lines(20.0, 100, start);
        for frame in 1..=5 {
            slow.advance(start + Duration::from_millis(frame * 16));
        }
        for frame in 1..=10 {
            fast.advance(start + Duration::from_millis(frame * 8));
        }
        assert!((slow.position - fast.position).abs() < 0.00001);
    }
}
