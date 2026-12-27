//! How far a movement in the settings window has come.
use std::time::Duration;

/// A switch's knob from one side to the other, and the message bar's way up.
pub const MOVE: Duration = Duration::from_millis(140);
/// A list coming into sight.
pub const FADE: Duration = Duration::from_millis(100);

/// Fast at first and slowing down: 0 at the start, 1 from `whole` on.
pub fn eased(gone: Duration, whole: Duration) -> f32 {
    1.0 - (1.0 - gone.as_secs_f32() / whole.as_secs_f32()).max(0.0).powi(3)
}

/// A switch as it was last painted, and the turn it is making.
pub struct Knob {
    on: bool,
    from: f32,
    /// The time the turn began, on the caller's clock; None at rest.
    since: Option<Duration>,
}

impl Knob {
    pub fn new(on: bool) -> Self {
        Self { on, from: on as u8 as f32, since: None }
    }
    /// Where the knob is: 0 for off, 1 for on.
    pub fn at(&self, now: Duration) -> f32 {
        let to = self.on as u8 as f32;
        self.since.map_or(to, |s| self.from + (to - self.from) * eased(now.saturating_sub(s), MOVE))
    }
    /// The switch is `on` now. Turned back half way, the knob goes back from there.
    pub fn turn(&mut self, on: bool, now: Duration, moves: bool) {
        if self.on != on {
            (self.from, self.on, self.since) = (self.at(now), on, moves.then_some(now));
        }
    }
    /// Until `settle`, whatever the clock says: a slow painting may have shown
    /// it on its way after the time was over.
    pub fn moving(&self) -> bool {
        self.since.is_some()
    }
    /// Ends a turn whose time is over, before it is painted for the last time.
    pub fn settle(&mut self, now: Duration) {
        self.since = self.since.filter(|&s| now.saturating_sub(s) < MOVE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn a_movement_begins_and_ends_in_place() {
        assert_eq!((eased(0 * MS, MOVE), eased(MOVE, MOVE), eased(9 * MOVE, MOVE)), (0.0, 1.0, 1.0));
        assert!(eased(MOVE / 2, MOVE) > 0.5);
    }

    #[test]
    fn a_switch_moves_only_when_it_is_turned() {
        let mut k = Knob::new(true);
        k.turn(true, 5 * MS, true);
        assert!(k.at(5 * MS) == 1.0 && !k.moving());
        k.turn(false, 10 * MS, true);
        assert!(k.at(10 * MS) == 1.0 && k.moving());
        k.settle(9 * MS + MOVE);
        assert!(k.moving());
        k.settle(10 * MS + MOVE);
        assert!(k.at(10 * MS + MOVE) == 0.0 && !k.moving());
    }

    #[test]
    fn a_switch_turned_back_half_way_does_not_jump() {
        let mut k = Knob::new(false);
        k.turn(true, 0 * MS, true);
        let half = k.at(40 * MS);
        k.turn(false, 40 * MS, true);
        assert!(half > 0.0 && half < 1.0 && k.at(40 * MS) == half);
        assert_eq!(k.at(40 * MS + MOVE), 0.0);
    }

    #[test]
    fn with_animations_off_a_switch_is_there_at_once() {
        let mut k = Knob::new(false);
        k.turn(true, 0 * MS, false);
        assert!(k.at(0 * MS) == 1.0 && !k.moving());
    }
}
