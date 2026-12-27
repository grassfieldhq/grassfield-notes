//! The window's frame and its toolbar pieces, in Grassfield's form: one bar of 52 points
//! across the window, the window's buttons in a capsule at its start, and the toolbar's
//! buttons in capsules of the same height. Sizes and opacities are those of Grassfield's
//! design tokens (`ui/tokens/tokens.json`), named beside each value.
//!
//! In a Grassfield session the window draws its own bar and buttons, as the system's apps
//! do. Elsewhere the desktop draws its title bar and the capsule is left out.

use super::*;
use crate::symbols::{self, Symbol};
use std::f32::consts::PI;

/// `window.unifiedHeight`
pub(super) const BAR: f32 = 52.0;
/// `window.capsuleHeight`, `toolbar.capsule`
const CAPSULE: f32 = 26.0;
/// `window.capsuleButtonSize`, `window.capsulePadding`, `window.capsuleGap`
const BUTTON: f32 = 22.0;
const PADDING: f32 = 2.0;
const GAP: f32 = 1.0;
/// `window.capsuleInsetUnified`
const INSET: f32 = 13.0;
/// `window.capsuleGlyphSize`, `window.capsuleGlyphStroke`
const GLYPH: f32 = 10.0;
const STROKE: f32 = 1.4;
/// `window.capsuleCloseSpan`, `…MinimizeSpan`, `…ZoomSpan`, `…ZoomRadius`
const CLOSE_SPAN: f32 = 7.0;
const MINIMIZE_SPAN: f32 = 8.0;
const ZOOM_SPAN: f32 = 7.0;
const ZOOM_RADIUS: f32 = 1.25;
/// `window.capsuleFillOpacityLight`, `…Dark`, `window.capsuleOutlineOpacity`
const FILL_LIGHT: f32 = 0.06;
const FILL_DARK: f32 = 0.10;
const OUTLINE: f32 = 0.10;
/// `window.capsuleHoverTintOpacity`, `…HoverOutlineOpacity`, `…PressedOpacity`, `…PressedShade`
const HOVER_TINT: f32 = 0.14;
const HOVER_OUTLINE: f32 = 0.35;
const PRESSED_TINT: f32 = 0.28;
const PRESSED_SHADE: f32 = 0.12;
/// `window.capsuleInactiveGlyphOpacity`
const INACTIVE_GLYPH: f32 = 0.38;
/// `window.closeColor`, `window.capsuleCloseGlyph`
const CLOSE: Color32 = Color32::from_rgb(0x9B, 0x4A, 0x35);
/// `motion.fast`
const FADE: f32 = 0.12;
/// `toolbar.groupButtonWidth`, `toolbar.buttonInset`, `control.toolIconSize`
const TOOL_WIDTH: f32 = 32.0;
const TOOL_INSET: f32 = 2.0;
const TOOL_ICON: f32 = 18.0;
/// `toolbar.capsuleFillOpacity`, `…Dark`, `toolbar.capsuleRimOpacity`
const GROUP_LIGHT: f32 = 0.7;
const GROUP_DARK: f32 = 0.06;
const GROUP_RIM: f32 = 0.10;
/// `toolbar.dividerHeight`, `toolbar.dividerOpacity`
const DIVIDER: f32 = 14.0;
const DIVIDER_INK: f32 = 0.2;
/// `radius.highlight`: the corner of a selected row
pub(super) const ROW_RADIUS: f32 = 7.0;
/// `control.focusOutline`: the ring round what the keyboard is on
const FOCUS: f32 = 3.0;

const CAPSULE_WIDTH: f32 = 2.0 * PADDING + 3.0 * BUTTON + 2.0 * GAP;

/// The screen's pixels: a line is sharp when it covers whole ones and starts on one.
#[derive(Clone, Copy)]
struct Grid(f32);

impl Grid {
    fn snap(self, v: f32) -> f32 {
        (v * self.0).round() / self.0
    }
    fn pixels(self, width: f32) -> f32 {
        (width * self.0).round().max(1.0)
    }
    fn stroke(self, width: f32) -> f32 {
        self.pixels(width) / self.0
    }
    /// A straight stroke's centre, near `v`: a pixel's centre for an odd width, an edge for an even one.
    fn centre(self, v: f32, width: f32) -> f32 {
        let d = v * self.0;
        (if self.pixels(width) as i32 % 2 == 1 { d.floor() + 0.5 } else { d.round() }) / self.0
    }
    fn rect(self, r: Rect) -> Rect {
        Rect::from_min_size(
            Pos2::new(self.snap(r.left()), self.snap(r.top())),
            Vec2::new(self.snap(r.width()), self.snap(r.height())),
        )
    }
}

/// A button of the toolbar.
pub(super) struct Tool<'a> {
    pub face: Face<'a>,
    /// what it does: its tooltip and its name for a screen reader
    pub tip: &'a str,
    /// what it stands for is on, or its menu is open
    pub on: bool,
    /// it stands for something that is on or off (a screen reader says which)
    pub toggles: bool,
    pub enabled: bool,
}

#[derive(Clone, Copy)]
pub(super) enum Face<'a> {
    Symbol(Symbol),
    /// a few letters ("H1")
    Text(&'a str),
}

impl<'a> Tool<'a> {
    pub fn new(symbol: Symbol, tip: &'a str) -> Self {
        Tool { face: Face::Symbol(symbol), tip, on: false, toggles: false, enabled: true }
    }
    pub fn text(text: &'a str, tip: &'a str) -> Self {
        Tool { face: Face::Text(text), tip, on: false, toggles: false, enabled: true }
    }
    pub fn on(self, on: bool) -> Self {
        Tool { on, toggles: true, ..self }
    }
    pub fn enabled(self, enabled: bool) -> Self {
        Tool { enabled, ..self }
    }
}

/// The room a group of `n` buttons takes.
pub(super) fn group_width(n: usize) -> f32 {
    n as f32 * TOOL_WIDTH
}

/// The ring round a control the keyboard is on.
pub(super) fn focus_ring(ui: &egui::Ui, t: &Theme, resp: &egui::Response, radius: f32) {
    if resp.has_focus() {
        let r = (radius + FOCUS).clamp(0.0, 255.0) as u8;
        ui.painter().rect_stroke(
            resp.rect.expand(1.0),
            CornerRadius::same(r),
            Stroke::new(FOCUS, t.accent),
            egui::StrokeKind::Outside,
        );
    }
}

/// Buttons that belong together, in one flat capsule. Gives each button's answer, in order.
pub(super) fn group(ui: &mut egui::Ui, t: &Theme, tools: &[Tool]) -> Vec<egui::Response> {
    let grid = Grid(ui.ctx().pixels_per_point());
    let (rect, _) = ui.allocate_exact_size(Vec2::new(group_width(tools.len()), CAPSULE), Sense::hover());
    let rect = grid.rect(rect);
    let fill = if t.dark { GROUP_DARK } else { GROUP_LIGHT };
    let rim = if crate::system::look().contrast { 0.5 } else { GROUP_RIM };
    let radius = CornerRadius::same((CAPSULE / 2.0) as u8);
    ui.painter().rect(
        rect,
        radius,
        Color32::WHITE.gamma_multiply(fill),
        Stroke::new(grid.stroke(1.0), t.text.gamma_multiply(rim)),
        egui::StrokeKind::Inside,
    );
    let mut answers: Vec<egui::Response> = Vec::with_capacity(tools.len());
    for (k, tool) in tools.iter().enumerate() {
        let r = Rect::from_min_size(
            Pos2::new(rect.left() + k as f32 * TOOL_WIDTH, rect.top()),
            Vec2::new(TOOL_WIDTH, rect.height()),
        );
        let id = ui.scope_id().with(("tool", tool.tip, k));
        let resp = ui.interact(r, id, if tool.enabled { Sense::click() } else { Sense::hover() });
        resp.widget_info(|| match tool.toggles {
            true => egui::WidgetInfo::selected(egui::Role::Button, tool.enabled, tool.on, tool.tip),
            false => egui::WidgetInfo::labeled(egui::Role::Button, tool.enabled, tool.tip),
        });
        let plate = if tool.on {
            0.14
        } else if !tool.enabled {
            0.0
        } else if resp.is_pointer_button_down_on() {
            0.16
        } else if resp.hovered() {
            0.08
        } else {
            0.0
        };
        if plate > 0.0 {
            ui.painter().rect_filled(
                r.shrink(TOOL_INSET),
                CornerRadius::same(((CAPSULE - 2.0 * TOOL_INSET) / 2.0) as u8),
                t.text.gamma_multiply(plate),
            );
        }
        let ink = if !tool.enabled {
            t.text.gamma_multiply(INACTIVE_GLYPH)
        } else if tool.on {
            t.accent_text
        } else {
            t.text
        };
        match tool.face {
            Face::Symbol(s) => {
                symbols::paint(ui.painter(), Rect::from_center_size(r.center(), Vec2::splat(TOOL_ICON)), s, ink)
            }
            Face::Text(s) => {
                let font = FontId::new(13.0, FontFamily::Name("bold".into()));
                ui.painter().text(r.center(), Align2::CENTER_CENTER, s, font, ink);
            }
        }
        focus_ring(ui, t, &resp, CAPSULE / 2.0);
        // a hairline between two buttons, never beside one that shows its plate
        if k > 0 && plate == 0.0 && !tools[k - 1].on && !answers[k - 1].hovered() {
            let x = rect.left() + grid.centre(k as f32 * TOOL_WIDTH, 1.0);
            ui.painter().vline(
                x,
                (r.center().y - DIVIDER / 2.0)..=(r.center().y + DIVIDER / 2.0),
                Stroke::new(grid.stroke(1.0), t.text.gamma_multiply(DIVIDER_INK)),
            );
        }
        answers.push(resp.on_hover_text(tool.tip));
    }
    answers
}

/// A button of its own: a group of one.
pub(super) fn tool(ui: &mut egui::Ui, t: &Theme, tool: Tool) -> egui::Response {
    group(ui, t, &[tool]).remove(0)
}

/// A push button, `Grassfield.Ui`'s `Button`: 24 high, corner 6. The main one of a view is
/// filled with the accent.
pub(super) fn button(ui: &mut egui::Ui, t: &Theme, symbol: Option<Symbol>, label: &str, main: bool) -> egui::Response {
    let ink = if main { t.on_accent } else { t.text };
    let fill = if main { t.accent } else { t.text.gamma_multiply(0.08) };
    let enabled = ui.is_enabled();
    let ink = if enabled { ink } else { ink.gamma_multiply(INACTIVE_GLYPH) };
    let galley = ui.painter().layout_no_wrap(label.to_string(), FontId::proportional(13.0), ink);
    let lead = if symbol.is_some() { 20.0 } else { 0.0 };
    let size = Vec2::new(galley.size().x + lead + 24.0, 24.0);
    let (r, resp) = ui.allocate_exact_size(size, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    let p = ui.painter();
    p.rect_filled(r, 6.0, fill);
    if resp.hovered() || resp.is_pointer_button_down_on() {
        let shade = if resp.is_pointer_button_down_on() { 0.14 } else { 0.06 };
        p.rect_filled(r, 6.0, ink.gamma_multiply(shade));
    }
    if let Some(s) = symbol {
        let at = Rect::from_center_size(Pos2::new(r.left() + 18.0, r.center().y), Vec2::splat(15.0));
        symbols::paint(p, at, s, ink);
    }
    p.galley(Pos2::new(r.left() + 12.0 + lead, r.center().y - galley.size().y / 2.0), galley, ink);
    focus_ring(ui, t, &resp, 6.0);
    resp
}

/// A small bare symbol in a 24-point target (clear a field, close a tab).
pub(super) fn small(ui: &mut egui::Ui, t: &Theme, symbol: Symbol, tip: &str) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
    if resp.hovered() {
        ui.painter().circle_filled(r.center(), 11.0, t.text.gamma_multiply(0.08));
    }
    symbols::paint(ui.painter(), Rect::from_center_size(r.center(), Vec2::splat(14.0)), symbol, t.muted);
    focus_ring(ui, t, &resp, 12.0);
    resp.on_hover_text(tip)
}

/// A symbol in a line of text, as tall as the line.
pub(super) fn inline(ui: &mut egui::Ui, symbol: Symbol, size: f32, ink: Color32) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(size, size.max(ui.spacing().interact_size.y)), Sense::hover());
    symbols::paint(ui.painter(), Rect::from_center_size(r.center(), Vec2::splat(size)), symbol, ink);
}

/// A setting that is on or off, `Grassfield.Ui`'s `Switch`, then its words. True when changed.
pub(super) fn switch(ui: &mut egui::Ui, t: &Theme, on: &mut bool, label: &str) -> bool {
    let galley = ui.painter().layout_no_wrap(label.to_string(), FontId::proportional(13.0), t.text);
    let size = Vec2::new(38.0 + 10.0 + galley.size().x, 24.0);
    let (r, mut resp) = ui.allocate_exact_size(size, Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Switch, ui.is_enabled(), *on, label));
    let time = if crate::system::look().still { 0.0 } else { FADE };
    let k = ui.ctx().animate_bool_with_time(resp.id, *on, time);
    let track = Rect::from_min_size(Pos2::new(r.left(), r.center().y - 10.0), Vec2::new(38.0, 20.0));
    let p = ui.painter();
    p.rect_filled(track, 10.0, t.text.gamma_multiply(0.18));
    p.rect_filled(track, 10.0, t.accent.gamma_multiply(k));
    let knob = Pos2::new(egui::lerp(track.left() + 10.0..=track.right() - 10.0, k), track.center().y);
    p.circle_filled(knob, 8.0, Color32::WHITE);
    p.galley(Pos2::new(track.right() + 10.0, r.center().y - galley.size().y / 2.0), galley, t.text);
    if resp.has_focus() {
        let edge = egui::StrokeKind::Outside;
        p.rect_stroke(track.expand(1.0), CornerRadius::same(11), Stroke::new(FOCUS, t.accent), edge);
    }
    resp.changed()
}

/// A line of a menu: its symbol, its words. As wide as the menu's least width, or its words.
pub(super) fn menu_item(ui: &mut egui::Ui, t: &Theme, symbol: Symbol, label: &str) -> egui::Response {
    menu_line(ui, t, symbol, label, false)
}

/// A line that opens a menu of its own.
pub(super) fn submenu(ui: &mut egui::Ui, t: &Theme, symbol: Symbol, label: &str, inside: impl FnOnce(&mut egui::Ui)) {
    let line = menu_line(ui, t, symbol, label, true);
    egui::containers::menu::SubMenu::new().show(ui, &line, inside);
}

fn menu_line(ui: &mut egui::Ui, t: &Theme, symbol: Symbol, label: &str, opens: bool) -> egui::Response {
    let galley = ui.painter().layout_no_wrap(label.to_string(), FontId::proportional(13.0), t.text);
    let want = Vec2::new((galley.size().x + 52.0).max(ui.min_rect().width()), 24.0);
    let (r, resp) = ui.allocate_exact_size(want, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::MenuItem, ui.is_enabled(), label));
    let on = resp.hovered() || resp.has_focus();
    if on {
        ui.painter().rect_filled(r, ROW_RADIUS, t.accent);
    }
    let ink = if on { t.on_accent } else { t.text };
    let at = |x: f32, side: f32| Rect::from_center_size(Pos2::new(x, r.center().y), Vec2::splat(side));
    symbols::paint(ui.painter(), at(r.left() + 16.0, 16.0), symbol, ink);
    if opens {
        symbols::paint(ui.painter(), at(r.right() - 12.0, 12.0), Symbol::ChevronRight, ink);
    }
    let y = r.center().y - galley.size().y / 2.0;
    ui.painter().galley_with_override_text_color(Pos2::new(r.left() + 32.0, y), galley, ink);
    resp
}

/// One stroke with round ends, in one shape (a pale ink stays even).
fn round_line(p: &egui::Painter, a: Pos2, b: Pos2, width: f32, ink: Color32) {
    let across = (b - a).normalized().rot90() * (width / 2.0);
    let arc = |c: Pos2, from: f32| (0..=8).map(move |k| c + Vec2::angled(from + k as f32 / 8.0 * PI) * (width / 2.0));
    let points: Vec<Pos2> = arc(a, across.angle() + PI).chain(arc(b, across.angle())).collect();
    p.add(egui::Shape::convex_polygon(points, ink, Stroke::NONE));
}

/// The symbol of a window button: 0 closes, 1 minimises, 2 zooms (`full`: to full screen).
fn window_symbol(p: &egui::Painter, button: Rect, k: usize, full: bool, ink: Color32, grid: Grid) {
    let size = grid.snap(GLYPH);
    let min = Pos2::new(grid.snap(button.center().x - size / 2.0), grid.snap(button.center().y - size / 2.0));
    let b = Rect::from_min_size(min, Vec2::splat(size));
    let mid = b.center();
    let width = grid.stroke(STROKE);
    match k {
        0 => {
            let h = CLOSE_SPAN / 2.0;
            round_line(p, mid + Vec2::new(-h, -h), mid + Vec2::new(h, h), width, ink);
            if ink.a() == 255 {
                round_line(p, mid + Vec2::new(h, -h), mid + Vec2::new(-h, h), width, ink);
            } else {
                // (two halves: a pale ink stays even where the strokes cross)
                let gap = width / std::f32::consts::SQRT_2;
                round_line(p, mid + Vec2::new(h, -h), mid + Vec2::new(gap, -gap), width, ink);
                round_line(p, mid + Vec2::new(-gap, gap), mid + Vec2::new(-h, h), width, ink);
            }
        }
        1 => {
            let y = b.top() + grid.centre(size / 2.0, STROKE);
            let h = MINIMIZE_SPAN / 2.0;
            round_line(p, Pos2::new(mid.x - h, y), Pos2::new(mid.x + h, y), width, ink);
        }
        _ if full => {
            let s = size / 2.0;
            for (corner, dx, dy) in [(b.left_bottom(), s, -s), (b.right_top(), -s, s)] {
                let points = vec![corner, corner + Vec2::new(dx, 0.0), corner + Vec2::new(0.0, dy)];
                p.add(egui::Shape::convex_polygon(points, ink, Stroke::NONE));
            }
        }
        _ => {
            let low = grid.centre((size - ZOOM_SPAN) / 2.0, STROKE);
            let q = Rect::from_min_max(b.min + Vec2::splat(low), b.max - Vec2::splat(low)).shrink(ZOOM_RADIUS);
            let corner = |c: Pos2, from: f32| {
                (0..=4).map(move |k| c + Vec2::angled((from + k as f32 / 4.0) * PI / 2.0) * ZOOM_RADIUS)
            };
            let points: Vec<Pos2> = corner(q.left_top(), 2.0)
                .chain(corner(q.right_top(), 3.0))
                .chain(corner(q.right_bottom(), 0.0))
                .chain(corner(q.left_bottom(), 1.0))
                .collect();
            p.add(egui::Shape::closed_line(points, Stroke::new(width, ink)));
        }
    }
}

/// Which column of the window this bar is the top of: the first one holds the window's
/// buttons (the last, when they are on the right).
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Column {
    pub first: bool,
    pub last: bool,
    /// the column's own margin on each side: the bar goes over it, to its edges
    pub margin: f32,
}

/// The top bar of a column: 52 points that move the window, with the window's buttons when
/// they are its own to draw. Gives the room left between them, for the column's tools.
pub(super) fn bar(ui: &mut egui::Ui, t: &Theme, column: Column) -> Rect {
    let (full, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), BAR), Sense::hover());
    let full = full.expand2(Vec2::new(column.margin, 0.0));
    let mut room = full.shrink2(Vec2::new(12.0, 0.0));
    if !crate::system::grassfield() {
        return room;
    }
    let id = ui.scope_id().with("bar");
    // (the pointer only: the bar is no stop of the Tab key)
    let back = ui.interact(full, id, Sense::CLICK | Sense::DRAG);
    if back.drag_started_by(egui::PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
    }
    if back.double_clicked() {
        zoom(ui.ctx());
    }
    let right = crate::system::look().controls_right;
    let (full_screen, focused) = ui.input(|i| (i.viewport().fullscreen == Some(true), i.focused));
    if full_screen || !(if right { column.last } else { column.first }) {
        return room;
    }
    let x = if right { full.right() - INSET - CAPSULE_WIDTH } else { full.left() + INSET };
    let at = Rect::from_min_size(Pos2::new(x, full.top() + INSET), Vec2::new(CAPSULE_WIDTH, CAPSULE));
    window_buttons(ui, t, at, focused);
    if right {
        room.max.x = x - 8.0;
    } else {
        room.min.x = x + CAPSULE_WIDTH + 8.0; // window.titleGap
    }
    room
}

fn zoom(ctx: &egui::Context) {
    let on = ctx.input(|i| i.viewport().maximized == Some(true));
    ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!on));
}

fn window_buttons(ui: &mut egui::Ui, t: &Theme, at: Rect, focused: bool) {
    let grid = Grid(ui.ctx().pixels_per_point());
    let capsule = grid.rect(at);
    // (a press on the capsule beside a button is not the bar's: it does not move the window)
    let whole = ui.interact(capsule, Id::unique("window-capsule"), Sense::CLICK | Sense::DRAG);
    let names = [crate::i18n::tr("Fermer"), crate::i18n::tr("Réduire"), crate::i18n::tr("Agrandir")];
    let buttons: Vec<(Rect, egui::Response)> = (0..3)
        .map(|k| {
            let min = capsule.min + Vec2::new(PADDING + k as f32 * (BUTTON + GAP), PADDING);
            let r = grid.rect(Rect::from_min_size(min, Vec2::splat(BUTTON)));
            let hit = r.expand2(Vec2::new(GAP / 2.0, PADDING));
            let resp = ui.interact(hit, Id::unique(("window-button", k)), Sense::CLICK);
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, names[k]));
            (r, resp)
        })
        .collect();
    let over = whole.contains_pointer() || buttons.iter().any(|(_, b)| b.contains_pointer());
    let down = buttons.iter().any(|(_, b)| b.is_pointer_button_down_on());
    let look = crate::system::look();
    // the accent comes at once under the pointer, and goes in a fade
    let fade = |id: Id, on: bool| {
        let time = if on || look.still { 0.0 } else { FADE };
        ui.ctx().animate_value_with_time(id, if on { 1.0 } else { 0.0 }, time)
    };
    let tinted = fade(Id::unique("window-capsule-tint"), over || down);
    let strong = if look.contrast { 2.0 } else { 1.0 };
    let rest = match (focused, t.dark) {
        (false, _) => 0.0,
        (_, true) => FILL_DARK,
        _ => FILL_LIGHT,
    };
    let round = CornerRadius::same((CAPSULE / 2.0) as u8);
    let p = ui.painter();
    let coat = |ink: Color32, fill: f32, line: f32, part: f32| {
        if part > 0.0 {
            let edge = Stroke::new(grid.stroke(1.0), ink.gamma_multiply((line * strong).min(1.0) * part));
            p.rect(capsule, round, ink.gamma_multiply(fill * part), edge, egui::StrokeKind::Inside);
        }
    };
    coat(t.text, rest, OUTLINE, 1.0 - tinted);
    coat(t.accent, if down { PRESSED_TINT } else { HOVER_TINT }, HOVER_OUTLINE, tinted);
    let full = over && ui.input(|i| i.modifiers.alt);
    for (k, (r, resp)) in buttons.iter().enumerate() {
        let on = resp.contains_pointer();
        let shown = fade(Id::unique(("window-button-disc", k)), on);
        let disc = if k == 0 { CLOSE } else { t.accent };
        if shown > 0.0 {
            p.circle_filled(r.center(), r.width() / 2.0, disc.gamma_multiply(shown));
            if resp.is_pointer_button_down_on() {
                p.circle_filled(r.center(), r.width() / 2.0, Color32::BLACK.gamma_multiply(PRESSED_SHADE));
            }
        }
        let ink = match (on, k) {
            (true, 0) => Color32::WHITE,
            (true, _) => t.on_accent,
            _ if focused || over => t.text,
            _ => t.text.gamma_multiply(INACTIVE_GLYPH),
        };
        window_symbol(p, *r, k, full, ink, grid);
    }
    let pressed = buttons.iter().position(|(_, b)| b.clicked());
    match pressed {
        Some(0) => ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close),
        Some(1) => ui.ctx().send_viewport_cmd(egui::ViewportCommand::Minimized(true)),
        Some(_) if full => ui.ctx().send_viewport_cmd(egui::ViewportCommand::Fullscreen(true)),
        Some(_) => zoom(ui.ctx()),
        None => {}
    }
}

/// How near an edge the pointer takes it to resize the window.
const EDGE: f32 = 5.0;

/// A window without the desktop's frame is resized from its edges here.
pub(super) fn resize_edges(ctx: &egui::Context) {
    if !crate::system::grassfield() {
        return;
    }
    use egui::viewport::ResizeDirection as D;
    let Some((at, pressed, fixed)) = ctx.input(|i| {
        let v = i.viewport();
        let fixed = v.maximized == Some(true) || v.fullscreen == Some(true);
        i.pointer.latest_pos().map(|p| (p, i.pointer.primary_pressed(), fixed))
    }) else {
        return;
    };
    let w = ctx.content_rect();
    if fixed || !w.contains(at) {
        return;
    }
    let (l, r) = (at.x < w.left() + EDGE, at.x > w.right() - EDGE);
    let (u, d) = (at.y < w.top() + EDGE, at.y > w.bottom() - EDGE);
    let (way, icon) = match (l, r, u, d) {
        (true, _, true, _) => (D::NorthWest, egui::CursorIcon::ResizeNorthWest),
        (_, true, true, _) => (D::NorthEast, egui::CursorIcon::ResizeNorthEast),
        (true, _, _, true) => (D::SouthWest, egui::CursorIcon::ResizeSouthWest),
        (_, true, _, true) => (D::SouthEast, egui::CursorIcon::ResizeSouthEast),
        (true, ..) => (D::West, egui::CursorIcon::ResizeWest),
        (_, true, ..) => (D::East, egui::CursorIcon::ResizeEast),
        (_, _, true, _) => (D::North, egui::CursorIcon::ResizeNorth),
        (.., true) => (D::South, egui::CursorIcon::ResizeSouth),
        _ => return,
    };
    ctx.set_cursor_icon(icon);
    if pressed {
        ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(way));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The capsule starts and ends on whole pixels, and its strokes cover whole ones.
    #[test]
    fn the_capsule_is_on_the_pixel_grid() {
        for ratio in [1.0, 1.25, 1.5, 2.0] {
            let g = Grid(ratio);
            let whole = |v: f32| (v * ratio - (v * ratio).round()).abs() < 0.01;
            let c = g.rect(Rect::from_min_size(Pos2::new(INSET, INSET), Vec2::new(CAPSULE_WIDTH, CAPSULE)));
            assert!([c.left(), c.top(), c.right(), c.bottom()].iter().all(|v| whole(*v)), "{ratio}: {c:?}");
            assert!(whole(g.centre(5.0, STROKE) - g.stroke(STROKE) / 2.0), "{ratio}");
        }
        assert_eq!(CAPSULE_WIDTH, 72.0);
    }

    #[test]
    fn the_close_button_can_be_read() {
        assert!(theme::contrast(Color32::WHITE, CLOSE) >= 4.5);
    }
}
