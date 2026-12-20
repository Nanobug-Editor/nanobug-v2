//! Time-based, reversible transitions. Time is monotonic seconds from the owning view.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Effect {
    Page,
    Dialog,
    Menu,
    Hint,
    Toast,
    Control,
    Selection,
}

/// Opacity only. Layout and hit testing always share the same geometry.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    pub opacity: f32,
}

impl Effect {
    pub fn duration(self, entering: bool) -> f64 {
        let (show, hide) = match self {
            Self::Page => (120, 100),
            Self::Hint | Self::Selection => (80, 80),
            Self::Dialog => (140, 100),
            Self::Menu => (100, 80),
            Self::Toast => (150, 100),
            Self::Control => (90, 90),
        };
        f64::from(if entering { show } else { hide }) / 1000.
    }

    pub fn pose(self, opacity: f32) -> Pose {
        Pose { opacity }
    }
}

/// A change of target always starts at the current visual value.
#[derive(Clone, Copy, Debug, Default)]
pub struct Tween {
    from: f32,
    to: f32,
    start: f64,
    duration: f64,
}

impl Tween {
    pub fn settled(value: f32) -> Self {
        Self {
            from: value,
            to: value,
            ..Self::default()
        }
    }
    pub fn at(&self, now: f64) -> f32 {
        if !self.active(now) {
            return self.to;
        }
        let remaining = (1. - (now - self.start) / self.duration).clamp(0., 1.);
        self.to + (self.from - self.to) * remaining.powi(3) as f32
    }
    pub fn active(&self, now: f64) -> bool {
        self.from != self.to && self.duration > 0. && now < self.start + self.duration
    }
    pub fn target(&self) -> f32 {
        self.to
    }
    pub fn retarget(&mut self, value: f32, now: f64, duration: f64) {
        if duration <= 0. {
            *self = Self::settled(value);
        } else if self.to != value {
            *self = Self {
                from: self.at(now),
                to: value,
                start: now,
                duration,
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reverse_from_current_without_restarting_on_repaint() {
        let mut t = Tween::default();
        t.retarget(1., 1., 0.12);
        let p = t.at(1.04);
        t.retarget(1., 1.04, 0.12);
        assert_eq!(p, t.at(1.04));
        t.retarget(0., 1.04, 0.1);
        assert_eq!(t.at(1.04), p);
        assert!(t.at(1.05) < p);
        t.retarget(1., 1.06, 0.);
        assert_eq!(t.at(1.06), 1.);
        assert!(!t.active(1.06));
    }
    #[test]
    fn every_effect_settles_and_does_not_drift_with_refresh_rate() {
        for effect in [
            Effect::Page,
            Effect::Dialog,
            Effect::Menu,
            Effect::Hint,
            Effect::Toast,
            Effect::Control,
            Effect::Selection,
        ] {
            let mut t = Tween::default();
            t.retarget(1., 0., effect.duration(true));
            for hz in [60, 144, 240] {
                let mut prev = 0.;
                for i in 0..=hz {
                    let pos = t.at(i as f64 / hz as f64);
                    assert!((prev..=1.).contains(&pos));
                    prev = pos;
                }
            }
            assert_eq!(
                effect.pose(t.at(1.)),
                Pose {
                    opacity: 1.,
                }
            );
            t.retarget(0., 1., effect.duration(false));
            assert_eq!(t.at(2.), 0.);
            assert!(!t.active(2.));
        }
    }
}
