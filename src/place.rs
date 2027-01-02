//! Where the card and the robot stand on a screen, and how far they were dragged from the usual spot.
use crate::card::WIDTH as CARD_WIDTH;
use crate::panel::Spot;
use smithay_client_toolkit::shell::wlr_layer::Anchor;
use std::path::Path;

const FROM_BOTTOM: f32 = 40.0;
const ROBOT_LOWER_BY: f32 = 26.0;
/// Between the box and the terminal above it.
pub const TERMINAL_GAP: f32 = 8.0;
/// The robot's window has empty room around it; this much leaves space for the tail of the speech bubble.
const ROBOT_OVERLAP: f32 = 24.0;
const FILE: &str = ".place";

/// Bottom centre. Needs no screen size, so it works before the screen is known.
pub const USUAL_CARD_SPOT: Spot = Spot {
    anchor: Anchor::BOTTOM,
    margin: (0, 0, FROM_BOTTOM as i32, 0),
};

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Moved {
    right: f32,
    down: f32,
}

fn from_bottom_left(left: f32, bottom: f32) -> Spot {
    Spot {
        anchor: Anchor::BOTTOM | Anchor::LEFT,
        margin: (0, 0, bottom.round() as i32, left.round() as i32),
    }
}

/// Like `clamp`, but a screen too small for the window does not break it.
fn within(value: f32, room: f32) -> f32 {
    value.min(room).max(0.0)
}

impl Moved {
    pub fn remembered(folder: &Path) -> Self {
        let read = || {
            let text = std::fs::read_to_string(folder.join(FILE)).ok()?;
            let (right, down) = text.trim().split_once(' ')?;
            let moved = Self {
                right: right.parse().ok()?,
                down: down.parse().ok()?,
            };
            (moved.right.is_finite() && moved.down.is_finite()).then_some(moved)
        };
        read().unwrap_or_default()
    }

    pub fn remember(self, folder: &Path) {
        let _ = std::fs::create_dir_all(folder);
        let _ = std::fs::write(folder.join(FILE), format!("{} {}\n", self.right, self.down));
    }

    /// Puts the card's bottom left corner here, counted from the screen's own bottom left corner,
    /// but never past the edge of the screen.
    pub fn to(corner: (f32, f32), screen: (f32, f32), card_height: f32) -> Self {
        let usual = Self::default().card_left(screen);
        Self {
            right: within(corner.0, screen.0 - CARD_WIDTH) - usual,
            down: FROM_BOTTOM - within(corner.1, screen.1 - card_height),
        }
    }

    pub fn card_corner(self, screen: (f32, f32), card_height: f32) -> (f32, f32) {
        (
            self.card_left(screen),
            self.card_bottom(screen, card_height),
        )
    }

    fn card_left(self, screen: (f32, f32)) -> f32 {
        within(
            (screen.0 - CARD_WIDTH) / 2.0 + self.right,
            screen.0 - CARD_WIDTH,
        )
    }

    fn card_bottom(self, screen: (f32, f32), height: f32) -> f32 {
        within(FROM_BOTTOM - self.down, screen.1 - height)
    }

    pub fn card(self, screen: (f32, f32), height: f32) -> Spot {
        from_bottom_left(self.card_left(screen), self.card_bottom(screen, height))
    }

    pub fn robot(self, screen: (f32, f32), size: (u32, u32), on_left: bool) -> Spot {
        let (width, height) = (size.0 as f32, size.1 as f32);
        let card = self.card_left(screen);
        let left = if on_left {
            card - width + ROBOT_OVERLAP
        } else {
            card + CARD_WIDTH - ROBOT_OVERLAP
        };
        let bottom = (FROM_BOTTOM - ROBOT_LOWER_BY - self.down)
            .min(screen.1 - height)
            .max(-ROBOT_LOWER_BY);
        from_bottom_left(left, bottom)
    }

    /// `stack` is how tall the card, the gap and the terminal are together.
    pub fn terminal(self, screen: (f32, f32), card_height: f32, stack: f32) -> Spot {
        let (left, bottom) = self.card_corner(screen, stack);
        from_bottom_left(left, bottom + card_height + TERMINAL_GAP)
    }

    /// The robot stays on its side of the card while it fits there.
    pub fn robot_goes_left(self, screen: (f32, f32), size: (u32, u32), is_on_left: bool) -> bool {
        let width = size.0 as f32 - ROBOT_OVERLAP;
        let card = self.card_left(screen);
        let (fits_left, fits_right) = (card >= width, card + CARD_WIDTH + width <= screen.0);
        fits_left && (is_on_left || !fits_right)
    }
}

/// How far right the card stands when the robot is on its left instead of its right.
pub fn card_shift_when_robot_changes_side(robot: (u32, u32)) -> f32 {
    CARD_WIDTH + robot.0 as f32 - 2.0 * ROBOT_OVERLAP
}

/// A screen among the others: its top left corner and its size.
pub struct ScreenArea {
    pub corner: (f32, f32),
    pub size: (f32, f32),
}

impl ScreenArea {
    pub fn holds(&self, (x, y): (f32, f32)) -> bool {
        let (x, y) = (x - self.corner.0, y - self.corner.1);
        (0.0..self.size.0).contains(&x) && (0.0..self.size.1).contains(&y)
    }

    /// From "left, up from the bottom" on this screen to "left, down" across all screens.
    pub fn global(&self, (left, bottom): (f32, f32)) -> (f32, f32) {
        (self.corner.0 + left, self.corner.1 + self.size.1 - bottom)
    }

    pub fn local(&self, (x, y): (f32, f32)) -> (f32, f32) {
        (x - self.corner.0, self.corner.1 + self.size.1 - y)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: (f32, f32) = (2560.0, 1440.0);
    const ROBOT: (u32, u32) = (264, 351);

    #[test]
    fn starts_at_the_bottom_centre() {
        assert_eq!(
            Moved::default().card(SCREEN, 100.0).margin,
            (0, 0, 40, 1010)
        );
        assert_eq!(
            Moved::default().robot(SCREEN, ROBOT, false).margin,
            (0, 0, 14, 1526)
        );
    }

    #[test]
    fn stays_on_the_screen() {
        let top_left = Moved::to((-9000.0, 9000.0), SCREEN, 100.0);
        assert_eq!(top_left.card(SCREEN, 100.0).margin, (0, 0, 1340, 0));
        assert_eq!(
            top_left.card(SCREEN, 600.0).margin,
            (0, 0, 840, 0),
            "a taller card grows downwards"
        );
        assert_eq!(top_left.robot(SCREEN, ROBOT, false).margin.2, 1089);
        let bottom_right = Moved::to((9000.0, -9000.0), SCREEN, 100.0);
        assert_eq!(bottom_right.card(SCREEN, 100.0).margin, (0, 0, 0, 2020));
    }

    #[test]
    fn robot_changes_side_only_when_it_must() {
        assert!(!Moved::default().robot_goes_left(SCREEN, ROBOT, false));
        assert!(Moved::default().robot_goes_left(SCREEN, ROBOT, true));
        assert!(Moved::to((9000.0, 40.0), SCREEN, 100.0).robot_goes_left(SCREEN, ROBOT, false));
        assert!(!Moved::to((0.0, 40.0), SCREEN, 100.0).robot_goes_left(SCREEN, ROBOT, true));
        assert!(
            !Moved::default().robot_goes_left((700.0, 500.0), ROBOT, false),
            "no room on either side"
        );
    }

    #[test]
    fn knows_where_things_are_across_screens() {
        let below = ScreenArea {
            corner: (1425.0, 1440.0),
            size: (2304.0, 1440.0),
        };
        assert!(
            below.holds((1425.0, 1440.0))
                && !below.holds((1425.0, 1439.0))
                && !below.holds((3729.0, 1500.0))
        );
        assert_eq!(below.global((10.0, 40.0)), (1435.0, 2840.0));
        assert_eq!(below.local(below.global((10.0, 40.0))), (10.0, 40.0));
    }

    #[test]
    fn remembers_where_it_was_put() {
        let folder =
            std::env::temp_dir().join(format!("quick-assistant-place-{}", std::process::id()));
        assert_eq!(Moved::remembered(&folder), Moved::default());
        let moved = Moved {
            right: -120.0,
            down: -300.5,
        };
        moved.remember(&folder);
        assert_eq!(Moved::remembered(&folder), moved);
        std::fs::write(folder.join(FILE), "NaN nonsense").unwrap();
        assert_eq!(Moved::remembered(&folder), Moved::default());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
