//! Pure geometry for the monitor canvas and for turning a selection into a tablet mapping.
//! Nothing here depends on GTK.

use crate::hyprland::{IRect, Mapping, Monitor};

/// Floating point rectangle (layout or canvas coordinates).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub fn contains(&self, px: f64, py: f64) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }
}

/// Logical rectangle of a monitor in layout coordinates: size divided by scale,
/// width and height swapped for 90/270 degree transforms (odd transform values).
pub fn effective_rect(m: &Monitor) -> Rect {
    let scale = if m.scale > 0.0 { m.scale } else { 1.0 };
    let (mut w, mut h) = (m.width as f64 / scale, m.height as f64 / scale);
    if m.transform.rem_euclid(2) == 1 {
        std::mem::swap(&mut w, &mut h);
    }
    Rect {
        x: m.x as f64,
        y: m.y as f64,
        w: w.round(),
        h: h.round(),
    }
}

/// Smallest rectangle containing all `rects`, or `None` when empty.
pub fn bounding_box(rects: &[Rect]) -> Option<Rect> {
    let first = rects.first()?;
    let (mut x0, mut y0) = (first.x, first.y);
    let (mut x1, mut y1) = (first.x + first.w, first.y + first.h);
    for r in &rects[1..] {
        x0 = x0.min(r.x);
        y0 = y0.min(r.y);
        x1 = x1.max(r.x + r.w);
        y1 = y1.max(r.y + r.h);
    }
    Some(Rect {
        x: x0,
        y: y0,
        w: x1 - x0,
        h: y1 - y0,
    })
}

/// Uniform scale and offset taking layout coordinates to canvas coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fit {
    pub scale: f64,
    pub offset_x: f64,
    pub offset_y: f64,
}

/// Fits `content` into a `width` x `height` canvas keeping aspect ratio, centered,
/// with `padding` on every side.
pub fn fit_to_canvas(content: Rect, width: f64, height: f64, padding: f64) -> Fit {
    let avail_w = (width - 2.0 * padding).max(1.0);
    let avail_h = (height - 2.0 * padding).max(1.0);
    let scale = if content.w > 0.0 && content.h > 0.0 {
        (avail_w / content.w).min(avail_h / content.h)
    } else {
        1.0
    };
    Fit {
        scale,
        offset_x: padding + (avail_w - content.w * scale) / 2.0 - content.x * scale,
        offset_y: padding + (avail_h - content.h * scale) / 2.0 - content.y * scale,
    }
}

impl Fit {
    pub fn to_canvas(&self, r: Rect) -> Rect {
        Rect {
            x: r.x * self.scale + self.offset_x,
            y: r.y * self.scale + self.offset_y,
            w: r.w * self.scale,
            h: r.h * self.scale,
        }
    }
}

/// Index of the monitor under the canvas point; later monitors win on overlap.
pub fn hit_test(rects: &[Rect], fit: &Fit, px: f64, py: f64) -> Option<usize> {
    rects
        .iter()
        .rposition(|r| fit.to_canvas(*r).contains(px, py))
}

/// Mapping that corresponds to a selection of monitors: none -> full desktop,
/// one -> that output, several -> the bounding box of their rectangles.
pub fn mapping_for_selection(monitors: &[Monitor], selected: &[bool]) -> Mapping {
    let chosen: Vec<&Monitor> = monitors
        .iter()
        .zip(selected)
        .filter(|(_, s)| **s)
        .map(|(m, _)| m)
        .collect();
    match chosen.as_slice() {
        [] => Mapping::Full,
        [one] => Mapping::Output(one.name.clone()),
        many => {
            let rects: Vec<Rect> = many.iter().map(|m| effective_rect(m)).collect();
            let b = bounding_box(&rects).expect("non-empty");
            Mapping::Region(IRect {
                x: b.x as i64,
                y: b.y as i64,
                w: b.w as i64,
                h: b.h as i64,
            })
        }
    }
}

/// Which monitors a mapping selects. A region selects the monitors inside it, but only
/// when their bounding box is exactly that region; otherwise nothing is selected.
pub fn selection_for_mapping(monitors: &[Monitor], mapping: &Mapping) -> Vec<bool> {
    match mapping {
        Mapping::Full => vec![false; monitors.len()],
        Mapping::Output(name) => monitors.iter().map(|m| &m.name == name).collect(),
        Mapping::Region(r) => {
            let inside: Vec<bool> = monitors
                .iter()
                .map(|m| {
                    let e = effective_rect(m);
                    e.x >= r.x as f64
                        && e.y >= r.y as f64
                        && e.x + e.w <= (r.x + r.w) as f64
                        && e.y + e.h <= (r.y + r.h) as f64
                })
                .collect();
            if mapping_for_selection(monitors, &inside) == *mapping {
                inside
            } else {
                vec![false; monitors.len()]
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mon(name: &str, x: i64, y: i64, w: i64, h: i64, scale: f64, transform: i64) -> Monitor {
        Monitor {
            name: name.into(),
            description: String::new(),
            width: w,
            height: h,
            x,
            y,
            scale,
            transform,
            focused: false,
        }
    }

    fn side_by_side() -> Vec<Monitor> {
        vec![
            mon("A", 0, 0, 1920, 1080, 1.0, 0),
            mon("B", 1920, 0, 1920, 1080, 1.0, 0),
        ]
    }

    #[test]
    fn effective_rect_applies_scale() {
        let r = effective_rect(&mon("A", 10, 20, 2880, 1800, 1.5, 0));
        assert_eq!((r.x, r.y, r.w, r.h), (10.0, 20.0, 1920.0, 1200.0));
    }

    #[test]
    fn effective_rect_swaps_for_rotation() {
        for t in [1, 3, 5, 7] {
            let r = effective_rect(&mon("A", 0, 0, 1920, 1080, 1.0, t));
            assert_eq!((r.w, r.h), (1080.0, 1920.0), "transform {t}");
        }
        for t in [0, 2, 4, 6] {
            let r = effective_rect(&mon("A", 0, 0, 1920, 1080, 1.0, t));
            assert_eq!((r.w, r.h), (1920.0, 1080.0), "transform {t}");
        }
    }

    #[test]
    fn effective_rect_ignores_bad_scale() {
        let r = effective_rect(&mon("A", 0, 0, 100, 50, 0.0, 0));
        assert_eq!((r.w, r.h), (100.0, 50.0));
    }

    #[test]
    fn bounding_box_handles_negative_and_empty() {
        assert!(bounding_box(&[]).is_none());
        let rects = [
            effective_rect(&mon("L", -1920, -200, 1920, 1080, 1.0, 0)),
            effective_rect(&mon("M", 0, 0, 2560, 1440, 1.0, 0)),
        ];
        let b = bounding_box(&rects).unwrap();
        assert_eq!((b.x, b.y, b.w, b.h), (-1920.0, -200.0, 4480.0, 1640.0));
    }

    #[test]
    fn fit_single_monitor_fills_and_centers() {
        let c = Rect {
            x: 0.0,
            y: 0.0,
            w: 1920.0,
            h: 1080.0,
        };
        let fit = fit_to_canvas(c, 532.0, 332.0, 16.0);
        assert!((fit.scale - 500.0 / 1920.0).abs() < 1e-9);
        let r = fit.to_canvas(c);
        assert!((r.x - 16.0).abs() < 1e-9);
        // vertically centered
        assert!((r.y + r.h / 2.0 - 166.0).abs() < 1e-9);
    }

    #[test]
    fn fit_vertical_stack_is_height_limited() {
        let rects = [
            effective_rect(&mon("T", 0, -1080, 1920, 1080, 1.0, 0)),
            effective_rect(&mon("B", 0, 0, 1920, 1080, 1.0, 0)),
        ];
        let b = bounding_box(&rects).unwrap();
        let fit = fit_to_canvas(b, 400.0, 300.0, 10.0);
        assert!((fit.scale - 280.0 / 2160.0).abs() < 1e-9);
        let top = fit.to_canvas(rects[0]);
        assert!((top.y - 10.0).abs() < 1e-9);
        let bottom = fit.to_canvas(rects[1]);
        assert!((bottom.y + bottom.h - 290.0).abs() < 1e-9);
    }

    #[test]
    fn fit_survives_tiny_canvas() {
        let c = Rect {
            x: 0.0,
            y: 0.0,
            w: 100.0,
            h: 100.0,
        };
        let fit = fit_to_canvas(c, 5.0, 5.0, 16.0);
        assert!(fit.scale.is_finite() && fit.scale > 0.0);
    }

    #[test]
    fn hit_test_picks_monitor_and_misses_gaps() {
        let ms = side_by_side();
        let rects: Vec<Rect> = ms.iter().map(effective_rect).collect();
        let fit = fit_to_canvas(bounding_box(&rects).unwrap(), 400.0, 200.0, 0.0);
        // scale = 400/3840; A spans x 0..200, B spans 200..400
        assert_eq!(hit_test(&rects, &fit, 50.0, 50.0), Some(0));
        assert_eq!(hit_test(&rects, &fit, 350.0, 50.0), Some(1));
        assert_eq!(hit_test(&rects, &fit, 50.0, 190.0), None);
    }

    #[test]
    fn selection_to_mapping() {
        let ms = side_by_side();
        assert_eq!(mapping_for_selection(&ms, &[false, false]), Mapping::Full);
        assert_eq!(
            mapping_for_selection(&ms, &[false, true]),
            Mapping::Output("B".into())
        );
        assert_eq!(
            mapping_for_selection(&ms, &[true, true]),
            Mapping::Region(IRect {
                x: 0,
                y: 0,
                w: 3840,
                h: 1080
            })
        );
    }

    #[test]
    fn region_mapping_uses_scale_rotation_and_negative_origin() {
        let ms = vec![
            mon("L", -1080, -300, 1920, 1080, 1.0, 1), // rotated: 1080x1920 at -1080,-300
            mon("M", 0, 0, 3840, 2160, 2.0, 0),        // 1920x1080
        ];
        assert_eq!(
            mapping_for_selection(&ms, &[true, true]),
            Mapping::Region(IRect {
                x: -1080,
                y: -300,
                w: 3000,
                h: 1920
            })
        );
    }

    #[test]
    fn region_mapping_reads_back_as_selection() {
        let ms = vec![
            mon("A", 0, 0, 1920, 1080, 1.0, 0),
            mon("B", 1920, 0, 1920, 1080, 1.0, 0),
            mon("C", 0, 1080, 1920, 1080, 1.0, 0),
        ];
        let sel = selection_for_mapping(
            &ms,
            &Mapping::Region(IRect {
                x: 0,
                y: 0,
                w: 3840,
                h: 1080,
            }),
        );
        assert_eq!(sel, vec![true, true, false]);
        // A region that is not the bounding box of a monitor set selects nothing.
        let none = selection_for_mapping(
            &ms,
            &Mapping::Region(IRect {
                x: 0,
                y: 0,
                w: 3000,
                h: 1080,
            }),
        );
        assert_eq!(none, vec![false, false, false]);
        assert_eq!(
            selection_for_mapping(&ms, &Mapping::Output("C".into())),
            vec![false, false, true]
        );
        assert_eq!(selection_for_mapping(&ms, &Mapping::Full), vec![false; 3]);
    }
}
