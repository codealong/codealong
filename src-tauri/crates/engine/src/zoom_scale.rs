//! Pure page-zoom steps and bounds shared between config/engine and the desktop windows' `zoom`
//! module (zoom.rs re-exports these alongside its Tauri webview/menu wiring).

use serde::{Deserialize, Serialize};

/// Actual size, in percent.
pub const ACTUAL: u32 = 100;
/// What ⌘= and ⌘- go through, in percent: a browser's steps, fine near actual size.
pub const ZOOMS: [u32; 11] = [50, 67, 75, 80, 90, ACTUAL, 110, 125, 150, 175, 200];
pub const MIN: u32 = ZOOMS[0];
pub const MAX: u32 = ZOOMS[ZOOMS.len() - 1];

/// Which way a key or the menu zooms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "ZoomStep"))]
#[serde(rename_all = "lowercase")]
pub enum Step {
    In,
    Out,
    Actual,
}

/// The zoom a step goes to from `now`: the next of `ZOOMS` up or down, so a zoom written by hand
/// between two goes to the nearer one that way, and no further than the ends.
pub fn stepped(now: u32, step: Step) -> u32 {
    match step {
        Step::Actual => ACTUAL,
        Step::In => ZOOMS.into_iter().find(|&z| z > now).unwrap_or(MAX),
        Step::Out => ZOOMS.into_iter().rev().find(|&z| z < now).unwrap_or(MIN),
    }
}

/// A zoom as a factor, within the ends: 1.25 for 125.
#[allow(dead_code)]
pub fn factor(percent: u32) -> f64 {
    f64::from(percent.clamp(MIN, MAX)) / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_go_through_the_zooms_and_stop_at_the_ends() {
        assert_eq!(stepped(100, Step::In), 110);
        assert_eq!(stepped(100, Step::Out), 90);
        assert_eq!(stepped(110, Step::Actual), 100);
        assert_eq!(stepped(MAX, Step::In), MAX);
        assert_eq!(stepped(MIN, Step::Out), MIN);
    }

    #[test]
    fn a_zoom_written_by_hand_steps_to_the_nearer_one_that_way() {
        assert_eq!(stepped(115, Step::In), 125);
        assert_eq!(stepped(115, Step::Out), 110);
        assert_eq!(stepped(300, Step::Out), MAX);
        assert_eq!(stepped(10, Step::In), MIN);
    }
}
