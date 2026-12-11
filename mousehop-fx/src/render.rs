//! Shared ARGB8888 frame rendering for pulse + portal.

use input_event::display::DisplayEdge;

use crate::geometry::{ACCENT_B, ACCENT_G, ACCENT_R, EdgeSegment, Phase, PortalPoint};

/// Soft edge pulse duration.
pub const PULSE_MS: u64 = 280;
/// Portal flash duration (overlaps the pulse).
pub const PORTAL_MS: u64 = 140;
/// On-axis thickness of the edge strip.
pub const STRIP_THICKNESS_PX: i32 = 12;
/// Portal blot radius in pixels.
pub const PORTAL_RADIUS_PX: i32 = 28;
/// Extra padding around the strip so the portal blot fits.
pub const PORTAL_PAD_PX: i32 = 36;

const FRAME_INTERVAL_MS: u64 = 16;

/// Ease in/out (smoothstep) for `t` in 0..=1.
pub fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Pulse strip alpha envelope over the full animation.
pub fn pulse_alpha(elapsed_ms: u64, phase: Phase) -> f32 {
    let t = elapsed_ms as f32 / PULSE_MS as f32;
    if t >= 1.0 {
        return 0.0;
    }
    let envelope = if t < 0.35 {
        smoothstep(t / 0.35)
    } else {
        smoothstep(1.0 - (t - 0.35) / 0.65)
    };
    let peak = match phase {
        Phase::Exit => 0.72,
        Phase::Enter => 0.65,
    };
    envelope * peak
}

/// Portal blot alpha; peaks early then fades.
pub fn portal_alpha(elapsed_ms: u64, phase: Phase) -> f32 {
    if elapsed_ms >= PORTAL_MS {
        return 0.0;
    }
    let t = elapsed_ms as f32 / PORTAL_MS as f32;
    let envelope = if t < 0.25 {
        smoothstep(t / 0.25)
    } else {
        smoothstep(1.0 - (t - 0.25) / 0.75)
    };
    let peak = match phase {
        Phase::Exit => 0.95,
        Phase::Enter => 0.85,
    };
    envelope * peak
}

/// Enter phase: pulse intensity falls off with distance from the portal
/// along the cross-axis (radiates outward). Exit is uniform along the strip.
pub fn enter_along_factor(cross: i32, portal_cross: i32, half_span: i32, phase: Phase) -> f32 {
    match phase {
        Phase::Exit => 1.0,
        Phase::Enter => {
            let span = half_span.max(1) as f32;
            let d = (cross - portal_cross).unsigned_abs() as f32 / span;
            (1.0 - d.clamp(0.0, 1.0)).max(0.15)
        }
    }
}

/// Bounding window that covers strip + portal padding.
#[derive(Clone, Copy, Debug)]
pub struct OverlayBounds {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

pub fn overlay_bounds(segment: EdgeSegment, portal: PortalPoint) -> OverlayBounds {
    let (sx, sy, sw, sh) = segment.strip_rect(STRIP_THICKNESS_PX);
    let (px, py) = segment.portal_point(portal);
    let pad = PORTAL_PAD_PX;
    let left = sx.min(px - pad);
    let top = sy.min(py - pad);
    let right = (sx + sw).max(px + pad);
    let bottom = (sy + sh).max(py + pad);
    OverlayBounds {
        x: left,
        y: top,
        width: (right - left).max(1),
        height: (bottom - top).max(1),
    }
}

pub fn total_duration_ms() -> u64 {
    PULSE_MS.max(PORTAL_MS)
}

pub fn frame_interval_ms() -> u64 {
    FRAME_INTERVAL_MS
}

/// Fill `pixels` (premultiplied BGRA, row-major) for the current frame.
pub fn render_frame(
    pixels: &mut [u8],
    bounds: OverlayBounds,
    segment: EdgeSegment,
    portal: PortalPoint,
    phase: Phase,
    elapsed_ms: u64,
) {
    let stride = bounds.width as usize * 4;
    if pixels.len() < stride * bounds.height as usize {
        return;
    }
    pixels.fill(0);

    let pulse_a = pulse_alpha(elapsed_ms, phase);
    let portal_a = portal_alpha(elapsed_ms, phase);
    if pulse_a <= 0.001 && portal_a <= 0.001 {
        return;
    }

    let (sx, sy, sw, sh) = segment.strip_rect(STRIP_THICKNESS_PX);
    let (px, py) = segment.portal_point(portal);
    let portal_cross = match segment.edge {
        DisplayEdge::Left | DisplayEdge::Right => py,
        DisplayEdge::Top | DisplayEdge::Bottom => px,
    };
    let half_span = (segment.len() / 2).max(1);

    if pulse_a > 0.001 {
        let x0 = sx.max(bounds.x);
        let y0 = sy.max(bounds.y);
        let x1 = (sx + sw).min(bounds.x + bounds.width);
        let y1 = (sy + sh).min(bounds.y + bounds.height);
        for y in y0..y1 {
            for x in x0..x1 {
                let cross = match segment.edge {
                    DisplayEdge::Left | DisplayEdge::Right => y,
                    DisplayEdge::Top | DisplayEdge::Bottom => x,
                };
                let along = enter_along_factor(cross, portal_cross, half_span, phase);
                let a = pulse_a * along;
                let on_axis = match segment.edge {
                    DisplayEdge::Left | DisplayEdge::Right => x - sx,
                    DisplayEdge::Top | DisplayEdge::Bottom => y - sy,
                };
                let edge_fade = {
                    let t = STRIP_THICKNESS_PX.max(1) as f32;
                    let d = on_axis as f32 / t;
                    let profile = match (segment.edge, phase) {
                        (DisplayEdge::Left, Phase::Exit)
                        | (DisplayEdge::Top, Phase::Exit)
                        | (DisplayEdge::Right, Phase::Enter)
                        | (DisplayEdge::Bottom, Phase::Enter) => 1.0 - d,
                        _ => d,
                    };
                    (0.35 + 0.65 * profile.clamp(0.0, 1.0)).clamp(0.0, 1.0)
                };
                blend_premul(
                    pixels,
                    stride,
                    (x - bounds.x) as usize,
                    (y - bounds.y) as usize,
                    ACCENT_R,
                    ACCENT_G,
                    ACCENT_B,
                    a * edge_fade,
                );
            }
        }
    }

    if portal_a > 0.001 {
        let r = PORTAL_RADIUS_PX;
        let x0 = (px - r).max(bounds.x);
        let y0 = (py - r).max(bounds.y);
        let x1 = (px + r + 1).min(bounds.x + bounds.width);
        let y1 = (py + r + 1).min(bounds.y + bounds.height);
        let r2 = (r * r) as f32;
        for y in y0..y1 {
            for x in x0..x1 {
                let dx = (x - px) as f32;
                let dy = (y - py) as f32;
                let dist2 = dx * dx + dy * dy;
                if dist2 > r2 {
                    continue;
                }
                let falloff = 1.0 - (dist2 / r2).sqrt();
                let a = portal_a * smoothstep(falloff);
                let boost = 1.0 + 0.25 * falloff;
                blend_premul(
                    pixels,
                    stride,
                    (x - bounds.x) as usize,
                    (y - bounds.y) as usize,
                    ((ACCENT_R as f32 * boost).min(255.0)) as u8,
                    ((ACCENT_G as f32 * boost).min(255.0)) as u8,
                    ((ACCENT_B as f32 * boost).min(255.0)) as u8,
                    a,
                );
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn blend_premul(pixels: &mut [u8], stride: usize, x: usize, y: usize, r: u8, g: u8, b: u8, a: f32) {
    let a = a.clamp(0.0, 1.0);
    if a <= 0.001 {
        return;
    }
    let i = y * stride + x * 4;
    if i + 3 >= pixels.len() {
        return;
    }
    let src_a = (a * 255.0) as u8;
    let src_b = ((b as f32) * a) as u8;
    let src_g = ((g as f32) * a) as u8;
    let src_r = ((r as f32) * a) as u8;

    let dst_b = pixels[i];
    let dst_g = pixels[i + 1];
    let dst_r = pixels[i + 2];
    let dst_a = pixels[i + 3];

    let inv = 1.0 - a;
    pixels[i] = src_b.saturating_add((dst_b as f32 * inv) as u8);
    pixels[i + 1] = src_g.saturating_add((dst_g as f32 * inv) as u8);
    pixels[i + 2] = src_r.saturating_add((dst_r as f32 * inv) as u8);
    pixels[i + 3] = src_a.saturating_add((dst_a as f32 * inv) as u8);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pulse_peaks_midway() {
        let mid = pulse_alpha(PULSE_MS / 3, Phase::Exit);
        let end = pulse_alpha(PULSE_MS, Phase::Exit);
        assert!(mid > 0.3);
        assert_eq!(end, 0.0);
    }

    #[test]
    fn overlay_bounds_include_portal() {
        let seg = EdgeSegment {
            edge: DisplayEdge::Right,
            start: 200,
            end: 800,
            coordinate: 1919,
        };
        let portal = PortalPoint::new(1919, 500);
        let b = overlay_bounds(seg, portal);
        assert!(b.x <= 1919 - PORTAL_PAD_PX);
        assert!(b.y <= 500 - PORTAL_PAD_PX);
        assert!(b.x + b.width > 1919);
        assert!(b.y + b.height > 500);
    }

    #[test]
    fn render_writes_nonzero_pixels() {
        let seg = EdgeSegment {
            edge: DisplayEdge::Left,
            start: 0,
            end: 100,
            coordinate: 0,
        };
        let portal = PortalPoint::new(0, 50);
        let bounds = overlay_bounds(seg, portal);
        let mut pixels = vec![0u8; (bounds.width * bounds.height * 4) as usize];
        render_frame(&mut pixels, bounds, seg, portal, Phase::Exit, 40);
        assert!(pixels.iter().any(|&p| p != 0));
    }
}
