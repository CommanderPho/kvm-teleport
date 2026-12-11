//! Segment / portal resolution for exit and enter flashes.

use input_event::display::{DisplayEdge, DisplayLayout};

/// Soft accent matching the Shared layout editor route stroke.
pub const ACCENT_R: u8 = 38; // ≈ 0.15 * 255
pub const ACCENT_G: u8 = 115; // ≈ 0.45 * 255
pub const ACCENT_B: u8 = 217; // ≈ 0.85 * 255

/// Cross-axis half-width for enter flashes when no full route interval is known.
pub const ENTER_PORTAL_WINDOW_PX: i32 = 160;

/// Exit / enter phase of a teleport flash.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Phase {
    Exit,
    Enter,
}

/// Active crossing interval in screen coordinates.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EdgeSegment {
    pub edge: DisplayEdge,
    /// Inclusive cross-axis start.
    pub start: i32,
    /// Exclusive cross-axis end.
    pub end: i32,
    /// On-axis edge pixel (last in-layout coordinate).
    pub coordinate: i32,
}

impl EdgeSegment {
    pub fn is_empty(self) -> bool {
        self.start >= self.end
    }

    pub fn len(self) -> i32 {
        (self.end - self.start).max(0)
    }

    pub fn clamp_cross(self, cross: i32) -> i32 {
        if self.is_empty() {
            return self.start;
        }
        cross.clamp(self.start, self.end - 1)
    }

    /// Axis-aligned screen rect covering the pulse strip (including thickness).
    pub fn strip_rect(self, thickness: i32) -> (i32, i32, i32, i32) {
        let t = thickness.max(1);
        match self.edge {
            DisplayEdge::Left => (self.coordinate, self.start, t, self.len().max(1)),
            DisplayEdge::Right => (self.coordinate - t + 1, self.start, t, self.len().max(1)),
            DisplayEdge::Top => (self.start, self.coordinate, self.len().max(1), t),
            DisplayEdge::Bottom => (self.start, self.coordinate - t + 1, self.len().max(1), t),
        }
    }

    pub fn portal_point(self, portal: PortalPoint) -> (i32, i32) {
        match self.edge {
            DisplayEdge::Left | DisplayEdge::Right => (self.coordinate, self.clamp_cross(portal.y)),
            DisplayEdge::Top | DisplayEdge::Bottom => (self.clamp_cross(portal.x), self.coordinate),
        }
    }
}

/// Screen-space portal flash center.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PortalPoint {
    pub x: i32,
    pub y: i32,
}

impl PortalPoint {
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }
}

/// Build an exit segment from an armed spatial route.
pub fn exit_segment_from_armed(
    edge: DisplayEdge,
    start: i32,
    end: i32,
    coordinate: i32,
) -> EdgeSegment {
    EdgeSegment {
        edge,
        start: start.min(end),
        end: start.max(end),
        coordinate,
    }
}

/// Fallback whole-edge segment from a layout bounding box + edge.
pub fn exit_segment_from_position(
    layout: &DisplayLayout,
    edge: DisplayEdge,
) -> Option<EdgeSegment> {
    let bounds = layout.bounds()?;
    let (start, end, coordinate) = match edge {
        DisplayEdge::Left => (bounds.y(), bounds.y() + bounds.height() as i32, bounds.x()),
        DisplayEdge::Right => (
            bounds.y(),
            bounds.y() + bounds.height() as i32,
            bounds.right() - 1,
        ),
        DisplayEdge::Top => (bounds.x(), bounds.x() + bounds.width() as i32, bounds.y()),
        DisplayEdge::Bottom => (
            bounds.x(),
            bounds.x() + bounds.width() as i32,
            bounds.bottom() - 1,
        ),
    };
    Some(EdgeSegment {
        edge,
        start,
        end,
        coordinate,
    })
}

/// Enter segment: prefer the exposed contour segment containing the portal.
pub fn enter_segment_from_layout(
    layout: &DisplayLayout,
    edge: DisplayEdge,
    portal: PortalPoint,
) -> Option<EdgeSegment> {
    let cross = match edge {
        DisplayEdge::Left | DisplayEdge::Right => portal.y,
        DisplayEdge::Top | DisplayEdge::Bottom => portal.x,
    };
    let segments = layout.exposed_segments(edge);
    if let Some(seg) = segments
        .iter()
        .find(|s| cross >= s.start && cross < s.end)
        .copied()
    {
        return Some(EdgeSegment {
            edge: seg.edge,
            start: seg.start,
            end: seg.end,
            coordinate: seg.coordinate,
        });
    }
    // Fall back to a short window around the portal on the bounding edge.
    let whole = exit_segment_from_position(layout, edge)?;
    Some(enter_segment_around_portal(
        whole,
        portal,
        ENTER_PORTAL_WINDOW_PX,
    ))
}

/// Center a window of `half_width * 2` on the portal along an existing edge.
pub fn enter_segment_around_portal(
    base: EdgeSegment,
    portal: PortalPoint,
    half_width: i32,
) -> EdgeSegment {
    let cross = match base.edge {
        DisplayEdge::Left | DisplayEdge::Right => portal.y,
        DisplayEdge::Top | DisplayEdge::Bottom => portal.x,
    };
    let half = half_width.max(1);
    let start = (cross - half).max(base.start);
    let end = (cross + half).min(base.end);
    EdgeSegment {
        edge: base.edge,
        start: if start < end { start } else { base.start },
        end: if start < end { end } else { base.end },
        coordinate: base.coordinate,
    }
}

/// Last-resort segment when display layout is unavailable: a short window
/// around the portal on the named edge (same geometry as capture's exit FX
/// fallback).
pub fn fallback_segment_around_portal(edge: DisplayEdge, portal: PortalPoint) -> EdgeSegment {
    let half = ENTER_PORTAL_WINDOW_PX / 2;
    let (start, end, coordinate) = match edge {
        DisplayEdge::Left | DisplayEdge::Right => (
            portal.y.saturating_sub(half),
            portal
                .y
                .saturating_add(half)
                .max(portal.y.saturating_sub(half) + 1),
            portal.x,
        ),
        DisplayEdge::Top | DisplayEdge::Bottom => (
            portal.x.saturating_sub(half),
            portal
                .x
                .saturating_add(half)
                .max(portal.x.saturating_sub(half) + 1),
            portal.y,
        ),
    };
    EdgeSegment {
        edge,
        start,
        end,
        coordinate,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use input_event::display::DisplayLayout;

    #[test]
    fn strip_rect_left_and_right() {
        let left = EdgeSegment {
            edge: DisplayEdge::Left,
            start: 100,
            end: 400,
            coordinate: 0,
        };
        assert_eq!(left.strip_rect(12), (0, 100, 12, 300));

        let right = EdgeSegment {
            edge: DisplayEdge::Right,
            start: 100,
            end: 400,
            coordinate: 1919,
        };
        assert_eq!(right.strip_rect(12), (1908, 100, 12, 300));
    }

    #[test]
    fn enter_window_clamped_to_base() {
        let base = EdgeSegment {
            edge: DisplayEdge::Right,
            start: 0,
            end: 1080,
            coordinate: 1919,
        };
        let portal = PortalPoint::new(1919, 10);
        let seg = enter_segment_around_portal(base, portal, 160);
        assert_eq!(seg.start, 0);
        assert_eq!(seg.end, 170);
        assert_eq!(seg.coordinate, 1919);
    }

    #[test]
    fn layout_enter_picks_exposed_segment() {
        let layout = DisplayLayout::new([(0, 0, 1920, 1080)]);
        let portal = PortalPoint::new(1919, 500);
        let seg = enter_segment_from_layout(&layout, DisplayEdge::Right, portal).unwrap();
        assert_eq!(seg.edge, DisplayEdge::Right);
        assert!(seg.start <= 500 && 500 < seg.end);
        assert_eq!(seg.coordinate, 1919);
    }

    #[test]
    fn fallback_segment_is_non_empty_around_portal() {
        let portal = PortalPoint::new(100, 200);
        let seg = fallback_segment_around_portal(DisplayEdge::Left, portal);
        assert!(!seg.is_empty());
        assert_eq!(seg.coordinate, 100);
        assert!(seg.start <= 200 && 200 < seg.end);
    }

    #[test]
    fn portal_point_snaps_to_edge() {
        let seg = EdgeSegment {
            edge: DisplayEdge::Top,
            start: 200,
            end: 800,
            coordinate: 0,
        };
        assert_eq!(seg.portal_point(PortalPoint::new(500, 99)), (500, 0));
    }
}
