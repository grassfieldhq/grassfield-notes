//! Left sidebar: sections and the tag tree.

use super::*;
use crate::symbols::{self, Symbol};

impl GrassApp {
    /// A row of a sidebar, `Grassfield.Ui`'s `SidebarRow`: 32 high, its symbol in one ink,
    /// filled with the accent when selected (paler in a window behind the others).
    pub(super) fn sidebar_row(
        ui: &mut egui::Ui,
        t: &Theme,
        symbol: Symbol,
        label: &str,
        count: Option<usize>,
        selected: bool,
        indent: f32,
    ) -> egui::Response {
        let w = ui.available_width();
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 32.0), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListBoxOption, true, selected, label));
        let p = ui.painter().clone();
        let lit = selected && ui.input(|i| i.focused);
        if selected {
            p.rect_filled(rect, chrome::ROW_RADIUS, if lit { t.row } else { t.sidebar_selected });
        } else if resp.hovered() {
            p.rect_filled(rect, chrome::ROW_RADIUS, t.sidebar_text.gamma_multiply(0.06));
        }
        let ink = if lit { t.row_ink } else { t.sidebar_text };
        let quiet = if lit { t.row_ink } else { t.sidebar_muted };
        let icon = Pos2::new(rect.left() + 18.0 + indent, rect.center().y);
        symbols::paint(&p, Rect::from_center_size(icon, Vec2::splat(17.0)), symbol, quiet);
        let count = count.filter(|c| *c > 0).map(|c| {
            p.text(
                Pos2::new(rect.right() - 10.0, rect.center().y),
                Align2::RIGHT_CENTER,
                c.to_string(),
                FontId::proportional(12.0),
                quiet,
            )
        });
        let left = rect.left() + 36.0 + indent;
        let room = count.map_or(rect.right() - 10.0, |c| c.left() - 8.0) - left;
        // (a name too long ends with "…")
        let mut job = egui::text::LayoutJob::simple_singleline(label.to_string(), FontId::proportional(13.0), ink);
        job.wrap = egui::text::TextWrapping::truncate_at_width(room.max(20.0));
        let g = p.layout_job(job);
        p.galley(Pos2::new(left, rect.center().y - g.size().y / 2.0), g, ink);
        chrome::focus_ring(ui, t, &resp, chrome::ROW_RADIUS);
        resp
    }

    /// The name of a part of the sidebar.
    fn sidebar_header(ui: &mut egui::Ui, t: &Theme, label: &str) {
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            ui.add_space(10.0);
            ui.label(
                egui::RichText::new(label)
                    .font(FontId::new(11.0, FontFamily::Name("bold".into())))
                    .extra_letter_spacing(0.66)
                    .color(t.sidebar_muted),
            );
        });
        ui.add_space(2.0);
    }

    pub(super) fn draw_logo(p: &egui::Painter, center: Pos2, t: &Theme) {
        // A small original mark: a round meadow with three grass blades.
        p.circle_filled(center, 11.0, t.accent);
        let base_y = center.y + 6.0;
        let blade = Stroke::new(2.0, Color32::WHITE);
        p.line_segment([Pos2::new(center.x - 4.0, base_y), Pos2::new(center.x - 6.0, center.y - 2.0)], blade);
        p.line_segment([Pos2::new(center.x, base_y), Pos2::new(center.x, center.y - 6.0)], blade);
        p.line_segment([Pos2::new(center.x + 4.0, base_y), Pos2::new(center.x + 6.5, center.y - 1.0)], blade);
    }

    pub(super) fn sidebar(&mut self, ui: &mut egui::Ui) {
        let t = self.theme();
        let full = ui.max_rect();
        chrome::bar(ui, &t, chrome::Column { first: true, last: false, margin: 8.0 });
        if !crate::system::grassfield() {
            // (the desktop's title bar is above: the app's mark and name start the sidebar)
            let at = Rect::from_center_size(
                Pos2::new(full.left() + 18.0, full.top() + chrome::BAR / 2.0),
                Vec2::splat(24.0),
            );
            match self.icon_textures.get(self.lib.settings.icon % icons::ICONS.len()) {
                Some(tex) => {
                    let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
                    ui.painter().image(tex.id(), at, uv, Color32::WHITE);
                }
                None => Self::draw_logo(ui.painter(), at.center(), &t),
            }
            ui.painter().text(
                Pos2::new(at.right() + 10.0, at.center().y),
                Align2::LEFT_CENTER,
                "Grassfield Notes",
                FontId::new(15.0, FontFamily::Name("bold".into())),
                t.sidebar_text,
            );
        }

        let entries: [(Symbol, Filter); 7] = [
            (Symbol::Document, Filter::All),
            (Symbol::Pin, Filter::Pinned),
            (Symbol::Checklist, Filter::Todo),
            (Symbol::Calendar, Filter::Today),
            (Symbol::Tag, Filter::Untagged),
            (Symbol::Archive, Filter::Archive),
            (Symbol::Trash, Filter::Trash),
        ];
        egui::ScrollArea::vertical()
            .id_salt("sidebar-scroll")
            .auto_shrink([false, false])
            .max_height((ui.available_height() - 46.0).max(60.0))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                for (symbol, f) in entries.iter() {
                    let count = self.lib.count(f);
                    let resp = Self::sidebar_row(ui, &t, *symbol, &f.label(), Some(count), self.filter == *f, 0.0);
                    if resp.clicked() {
                        self.actions.push(Action::SetFilter(f.clone()));
                    }
                    if *f == Filter::Trash && count > 0 {
                        resp.context_menu(|ui| {
                            ui.set_min_width(200.0);
                            if chrome::menu_item(ui, &t, Symbol::Trash, crate::i18n::tr("Vider la corbeille")).clicked()
                            {
                                self.actions.push(Action::Ask(Confirm::EmptyTrash));
                                ui.close();
                            }
                        });
                    }
                }
                // Markdown files opened on their own
                if !self.files.is_empty() {
                    Self::sidebar_header(ui, &t, crate::i18n::tr("FICHIERS OUVERTS"));
                    let names: Vec<(usize, String)> =
                        self.files.iter().enumerate().map(|(k, f)| (k, f.name())).collect();
                    for (k, name) in names {
                        let resp = Self::sidebar_row(ui, &t, Symbol::Document, &name, None, false, 0.0);
                        if resp.clicked() {
                            self.active_file = Some(k);
                        }
                    }
                }
                Self::sidebar_header(ui, &t, crate::i18n::tr("TAGS"));
                let tags = self.lib.all_tags();
                if tags.is_empty() {
                    ui.horizontal(|ui| {
                        ui.add_space(12.0);
                        ui.label(
                            egui::RichText::new(crate::i18n::tr("Tapez #tag dans une note"))
                                .size(12.5)
                                .color(t.sidebar_muted),
                        );
                    });
                }
                for tag in tags.iter() {
                    let parts: Vec<&str> = tag.split('/').collect();
                    // only show if all parents are expanded
                    let mut visible = true;
                    let mut acc = String::new();
                    for part in &parts[..parts.len() - 1] {
                        if !acc.is_empty() {
                            acc.push('/');
                        }
                        acc.push_str(part);
                        if !self.lib.expanded_tags.contains(&acc) {
                            visible = false;
                        }
                    }
                    if !visible {
                        continue;
                    }
                    let depth = parts.len() - 1;
                    let has_children =
                        tags.iter().any(|o| o.starts_with(tag.as_str()) && o[tag.len()..].starts_with('/'));
                    let name = parts.last().unwrap();
                    let f = Filter::Tag(tag.clone());
                    let count = self.lib.count(&f);
                    let indent = depth as f32 * 14.0;
                    let resp =
                        Self::sidebar_row(ui, &t, Symbol::NumberSign, name, Some(count), self.filter == f, indent);
                    if has_children {
                        let expanded = self.lib.expanded_tags.contains(tag);
                        let tri = Rect::from_center_size(
                            Pos2::new(resp.rect.left() + 4.0 + indent, resp.rect.center().y),
                            Vec2::splat(12.0),
                        );
                        let tri_resp = ui.interact(tri, Id::unique(("tri", tag)), Sense::click());
                        let c = tri.center();
                        let pts = if expanded {
                            vec![
                                Pos2::new(c.x - 4.0, c.y - 2.0),
                                Pos2::new(c.x + 4.0, c.y - 2.0),
                                Pos2::new(c.x, c.y + 3.0),
                            ]
                        } else {
                            vec![
                                Pos2::new(c.x - 2.0, c.y - 4.0),
                                Pos2::new(c.x - 2.0, c.y + 4.0),
                                Pos2::new(c.x + 3.0, c.y),
                            ]
                        };
                        ui.painter().add(egui::Shape::convex_polygon(pts, t.sidebar_muted, Stroke::NONE));
                        if tri_resp.clicked() || resp.double_clicked() {
                            self.actions.push(Action::ToggleTagExpanded(tag.clone()));
                        }
                    }
                    if resp.clicked() {
                        self.actions.push(Action::SetFilter(f.clone()));
                    }
                    resp.context_menu(|ui| {
                        ui.set_min_width(220.0);
                        if chrome::menu_item(ui, &t, Symbol::Pencil, crate::i18n::tr("Renommer le tag…")).clicked() {
                            self.actions.push(Action::StartRenameTag(tag.clone()));
                            ui.close();
                        }
                        if chrome::menu_item(ui, &t, Symbol::Trash, crate::i18n::tr("Retirer le tag des notes"))
                            .clicked()
                        {
                            self.actions.push(Action::Ask(Confirm::DeleteTag(tag.clone())));
                            ui.close();
                        }
                    });
                }
                ui.add_space(12.0);
            });

        // bottom bar
        let bottom = Rect::from_min_max(Pos2::new(full.left(), full.bottom() - 40.0), full.max);
        let (row, side) = bottom.split_left_right_at_x(bottom.right() - 40.0);
        ui.scope_builder(egui::UiBuilder::new().max_rect(row), |ui| {
            let r = Self::sidebar_row(ui, &t, Symbol::Gear, crate::i18n::tr("Réglages"), None, false, 0.0);
            if r.clicked() {
                self.show_settings = !self.show_settings;
            }
        });
        let side = side.with_max_y(row.top() + 32.0);
        ui.scope_builder(egui::UiBuilder::new().max_rect(side).layout(Layout::right_to_left(Align::Center)), |ui| {
            let symbol = if t.dark { Symbol::Sun } else { Symbol::Moon };
            if chrome::tool(ui, &t, chrome::Tool::new(symbol, crate::i18n::tr("Basculer clair / sombre"))).clicked() {
                // back to the last theme used of the other kind
                let all = theme::all();
                let kept = self.lib.settings.other_theme.filter(|i| all.get(*i).is_some_and(|o| o.dark != t.dark));
                self.lib.settings.choose_theme(kept.unwrap_or(if t.dark {
                    theme::GRASSFIELD_LIGHT
                } else {
                    theme::GRASSFIELD_DARK
                }));
                self.dirty = true;
            }
        });
    }
}
