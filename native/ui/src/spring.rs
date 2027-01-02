//! A damped spring: every animation of the app is one, so a motion changed halfway carries on from where it is, at
//! the speed it had, instead of jumping or restarting.

#[derive(Clone, Copy, Debug)]
pub struct Spring {
    pub value: f32,
    velocity: f32,
    pub target: f32,
    stiffness: f32,
    damping: f32,
}

impl Spring {
    /// Stiffness and damping ratio (1 is critical: no overshoot; below it, a small settle).
    pub const fn with(value: f32, stiffness: f32, ratio: f32) -> Self {
        // 2·ratio·√k, with √k by Newton's method for a const fn.
        let mut s = stiffness / 2.0;
        let mut i = 0;
        while i < 12 {
            s = 0.5 * (s + stiffness / s);
            i += 1;
        }
        Self { value, velocity: 0.0, target: value, stiffness, damping: 2.0 * ratio * s }
    }

    /// Surfaces that move (drawer, menus, focus): smooth, a hint of settle.
    pub const fn smooth(value: f32) -> Self { Self::with(value, 210.0, 0.88) }

    /// Dialogs and sheets: as smooth, a little quicker.
    pub const fn dialog(value: f32) -> Self { Self::with(value, 330.0, 0.9) }

    /// Hover and press: quick and firm.
    pub const fn quick(value: f32) -> Self { Self::with(value, 620.0, 0.92) }

    pub fn to(&mut self, target: f32) { self.target = target }

    pub fn set(&mut self, value: f32) {
        self.value = value;
        self.target = value;
        self.velocity = 0.0;
    }

    /// Lets go of it at a speed.
    pub fn fling(&mut self, target: f32, velocity: f32) { (self.target, self.velocity) = (target, velocity) }

    /// The same seen from where it goes, when it goes from none to one: back from where it is, its speed turned.
    pub fn turned(self) -> Self { Self { value: 1.0 - self.value, velocity: -self.velocity, target: 1.0, ..self } }

    /// The same the other way around.
    pub fn opposite(self) -> Self { Self { value: -self.value, velocity: -self.velocity, target: -self.target, ..self } }

    /// Thrown, its speed changes by as much.
    pub fn kick(&mut self, by: f32) { self.velocity += by }

    /// Whether it is no further than `near` from where it goes, nor soon will be.
    pub fn still(&self, near: f32) -> bool { (self.value - self.target).abs() < near && self.velocity.abs() < near * self.stiffness.sqrt() }

    /// Moves it and where it goes, by as much.
    pub fn shift(&mut self, by: f32) {
        self.value += by;
        self.target += by;
    }

    pub fn settled(&self) -> bool { self.value == self.target && self.velocity == 0.0 }

    /// Moves on by `dt` seconds; returns whether it still moves.
    pub fn step(&mut self, dt: f32) -> bool {
        if self.settled() { return false }
        let mut left = dt.min(1.0 / 20.0);
        while left > 0.0 {
            let h = left.min(1.0 / 480.0);
            let force = -self.stiffness * (self.value - self.target) - self.damping * self.velocity;
            self.velocity += force * h;
            self.value += self.velocity * h;
            left -= h;
        }
        // Far from zero (a place, in pixels), a step can be too small for the number to hold it: the last thousandths would
        // never be made, and frames would be asked for without end.
        let near = 0.0004_f32.max(self.target.abs() * 4e-6);
        if (self.value - self.target).abs() < near && self.velocity.abs() < near * 10.0 {
            self.value = self.target;
            self.velocity = 0.0;
        }
        !self.settled()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn settles_on_target() {
        let mut s = super::Spring::smooth(0.0);
        s.to(1.0);
        let mut frames = 0;
        while s.step(1.0 / 120.0) {
            frames += 1;
            assert!(s.value < 1.08, "overshoots by {}", s.value - 1.0);
        }
        assert_eq!(s.value, 1.0);
        assert!(frames < 120, "takes {frames} frames");
    }

    #[test]
    fn settles_far_from_zero() {
        for make in [super::Spring::smooth, super::Spring::dialog, super::Spring::quick, |v| super::Spring::with(v, 380.0, 0.78)] {
            for fps in [60.0, 144.0] {
                for i in 0..400 {
                    let mut s = make(3.7 * i as f32);
                    s.to(4000.0 - 9.3 * i as f32);
                    let mut frames = 0;
                    while s.step(1.0 / fps) {
                        frames += 1;
                        assert!(frames < 400, "to {} is still at {}", s.target, s.value);
                    }
                }
            }
        }
    }
}
