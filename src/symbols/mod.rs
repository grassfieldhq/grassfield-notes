//! The window's icons, drawn as lines so they are sharp at every size and take the
//! colour of the text beside them. The drawings are in `assets/symbols`.

// (coordinates of drawings: one that is near 6.28 is not a circle constant)
#[allow(clippy::approx_constant)]
mod shapes;

use eframe::egui::{self, Color32, Pos2, Rect, Shape, Stroke, Vec2};
pub use shapes::Symbol;
#[cfg(test)]
pub use shapes::ALL;

/// The side of the box the drawings are made in, and the width of their line.
const BOX: f32 = 24.0;
const LINE: f32 = 1.75;

/// One line of a drawing.
struct Line {
    points: &'static [(f32, f32)],
    closed: bool,
    /// triangles (indices of points) that fill it
    fill: &'static [u32],
    stroke: bool,
}

/// Draw a symbol centred in `rect`, as large as its shorter side.
pub fn paint(p: &egui::Painter, rect: Rect, symbol: Symbol, ink: Color32) {
    let side = rect.width().min(rect.height());
    let ppp = p.ctx().pixels_per_point();
    // the box starts on a whole pixel, so the same symbol looks the same everywhere
    let snap = |v: f32| (v * ppp).round() / ppp;
    let min = Pos2::new(snap(rect.center().x - side / 2.0), snap(rect.center().y - side / 2.0));
    let k = side / BOX;
    // never thinner than a pixel of the screen
    let width = (LINE * k).max(1.0 / ppp);
    for line in shapes::lines(symbol) {
        let at: Vec<Pos2> = line.points.iter().map(|(x, y)| min + Vec2::new(*x, *y) * k).collect();
        if !line.fill.is_empty() {
            let mut mesh = egui::Mesh::default();
            for q in &at {
                mesh.colored_vertex(*q, ink);
            }
            mesh.indices.extend_from_slice(line.fill);
            p.add(Shape::mesh(mesh));
        }
        if !line.stroke {
            continue;
        }
        if line.closed {
            p.add(Shape::closed_line(at, Stroke::new(width, ink)));
        } else {
            // round ends
            for end in [at[0], at[at.len() - 1]] {
                p.circle_filled(end, width / 2.0, ink);
            }
            if at.len() > 1 {
                p.add(Shape::line(at, Stroke::new(width, ink)));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_symbol_is_drawn_inside_its_box() {
        for s in ALL {
            let lines = shapes::lines(s);
            assert!(!lines.is_empty(), "{s:?}");
            for l in lines {
                assert!(l.points.iter().all(|(x, y)| (0.0..=BOX).contains(x) && (0.0..=BOX).contains(y)), "{s:?}");
                assert!(l.fill.len().is_multiple_of(3), "{s:?}");
                assert!(l.fill.iter().all(|i| (*i as usize) < l.points.len()), "{s:?}");
            }
        }
    }
}
