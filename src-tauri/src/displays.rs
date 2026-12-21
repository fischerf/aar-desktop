//! Keeps the mascot in its place when the displays change: new resolution or
//! scaling, a monitor plugged in or out, the taskbar moved or resized.
//!
//! The place the user chose (`Home`) is stored together with the monitor it was
//! chosen on. After a change the new corner is always computed from there, not
//! from the last corner, so going back to the old resolution (or plugging the
//! monitor in again) brings the mascot back to exactly where it was.

use tauri::WebviewWindow;

/// Work-area rectangle `(x, y, width, height)` in physical pixels.
pub type Area = (i32, i32, i32, i32);

#[derive(Clone, Debug, PartialEq)]
pub struct Display {
    pub name: Option<String>,
    /// Whole monitor.
    pub bounds: Area,
    /// Monitor without the taskbar.
    pub work: Area,
    pub scale: f64,
    pub primary: bool,
}

/// Bottom-right corner of the window as the user placed it, and its monitor then.
#[derive(Clone, Debug, PartialEq)]
pub struct Home {
    pub anchor: (i32, i32),
    pub display: Display,
}

/// The connected monitors; empty if they cannot be read right now.
pub fn current(win: &WebviewWindow) -> Vec<Display> {
    let primary = win.primary_monitor().ok().flatten().map(|m| *m.position());
    win.available_monitors()
        .unwrap_or_default()
        .iter()
        .map(|m| {
            let (p, s, a) = (m.position(), m.size(), m.work_area());
            Display {
                name: m.name().cloned(),
                bounds: (p.x, p.y, s.width as i32, s.height as i32),
                work: (a.position.x, a.position.y, a.size.width as i32, a.size.height as i32),
                scale: m.scale_factor(),
                primary: primary == Some(*p),
            }
        })
        .collect()
}

/// The place `anchor` on the monitor it is on (the corner itself lies just outside the window).
pub fn home_at(displays: &[Display], anchor: (i32, i32)) -> Option<Home> {
    let (x, y) = (anchor.0 - 1, anchor.1 - 1);
    let on = |d: &&Display| {
        let (bx, by, bw, bh) = d.bounds;
        x >= bx && x < bx + bw && y >= by && y < by + bh
    };
    displays.iter().find(on).map(|d| Home { anchor, display: d.clone() })
}

/// Where the corner belongs on the displays as they are now: same monitor (else
/// the primary one), same distance to the nearer edges, adjusted to the scaling.
pub fn relocate(home: &Home, displays: &[Display]) -> Option<(i32, i32)> {
    let old = &home.display;
    let same_name = |d: &&Display| d.name.is_some() && d.name == old.name;
    let new = displays
        .iter()
        // Two monitors of the same model can share a name on Linux.
        .find(|d| same_name(d) && d.bounds.0 == old.bounds.0 && d.bounds.1 == old.bounds.1)
        .or_else(|| displays.iter().find(same_name))
        .or_else(|| displays.iter().find(|d| d.primary))
        .or_else(|| displays.first())?;
    let ratio = new.scale / old.scale;
    Some((
        rebase(home.anchor.0, (old.work.0, old.work.2), (new.work.0, new.work.2), ratio),
        rebase(home.anchor.1, (old.work.1, old.work.3), (new.work.1, new.work.3), ratio),
    ))
}

/// One axis; `old` and `new` are `(start, length)`.
fn rebase(pos: i32, old: (i32, i32), new: (i32, i32), ratio: f64) -> i32 {
    let (from_start, from_end) = (pos - old.0, old.0 + old.1 - pos);
    // At most to the middle, so a place mid-screen does not end up at the opposite edge.
    let scaled = |distance: i32| ((distance as f64 * ratio).round() as i32).min(new.1 / 2);
    if from_end <= from_start {
        new.0 + new.1 - scaled(from_end)
    } else {
        new.0 + scaled(from_start)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn display(name: &str, x: i32, w: i32, h: i32, scale: f64, primary: bool) -> Display {
        let bar = (48.0 * scale) as i32;
        Display { name: Some(name.into()), bounds: (x, 0, w, h), work: (x, 0, w, h - bar), scale, primary }
    }

    #[test]
    fn stays_in_the_corner_when_the_resolution_changes() {
        let big = [display("A", 0, 3840, 2160, 1.0, true)];
        let small = [display("A", 0, 1920, 1080, 1.0, true)];
        let home = home_at(&big, (3828, 2100)).unwrap();
        assert_eq!(relocate(&home, &small), Some((1908, 1020)));
        assert_eq!(relocate(&home, &big), Some((3828, 2100)));
        let home = home_at(&small, (1908, 1020)).unwrap();
        assert_eq!(relocate(&home, &big), Some((3828, 2100)));
    }

    #[test]
    fn keeps_the_nearer_edges_and_the_middle() {
        let big = [display("A", 0, 3840, 2160, 1.0, true)];
        let small = [display("A", 0, 1280, 720, 1.0, true)];
        // Top left: the corner is one window size away from the edges.
        assert_eq!(relocate(&home_at(&big, (150, 150)).unwrap(), &small), Some((150, 150)));
        // Right of the middle: not thrown to the left edge.
        assert_eq!(relocate(&home_at(&big, (2040, 2100)).unwrap(), &small), Some((640, 660)));
    }

    #[test]
    fn follows_the_scaling() {
        let before = [display("A", 0, 3840, 2160, 1.0, true)];
        let after = [display("A", 0, 3840, 2160, 2.0, true)];
        let home = home_at(&before, (3828, 2100)).unwrap();
        assert_eq!(relocate(&home, &after), Some((3840 - 24, 2160 - 96 - 24)));
    }

    #[test]
    fn follows_its_monitor_and_comes_back_after_unplugging() {
        let both = [display("A", 0, 3840, 2160, 1.0, true), display("B", 3840, 1920, 1080, 1.0, false)];
        let home = home_at(&both, (5748, 1020)).unwrap();
        assert_eq!(home.display.name.as_deref(), Some("B"));
        // The monitor on the left got narrower, B moved along.
        let moved = [display("A", 0, 1920, 1080, 1.0, true), display("B", 1920, 1920, 1080, 1.0, false)];
        assert_eq!(relocate(&home, &moved), Some((3828, 1020)));
        assert_eq!(relocate(&home, &both[..1]), Some((3828, 2100)));
        assert_eq!(relocate(&home, &both), Some((5748, 1020)));
        assert_eq!(relocate(&home, &[]), None);
    }
}
