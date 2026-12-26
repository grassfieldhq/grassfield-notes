//! Middle column: title, search and the list of notes.

use super::*;
use crate::symbols::{self, Symbol};
use chrome::{menu_item, Tool};

impl GrassApp {
    /// The buttons over the list, from the right: sort and more, scan, new note; the
    /// sections and tags when the sidebar is hidden.
    fn list_tools(&mut self, ui: &mut egui::Ui, t: &Theme) {
        let sorted = chrome::tool(ui, t, Tool::new(Symbol::ChevronUpDown, crate::i18n::tr("Trier et importer")));
        egui::Popup::menu(&sorted).show(|ui| self.list_menu(ui, t));
        if self.filter == Filter::Trash {
            let full = self.lib.count(&Filter::Trash) > 0;
            let tip = crate::i18n::tr("Effacer pour de bon toutes les notes de la corbeille");
            if chrome::tool(ui, t, Tool::new(Symbol::Trash, tip).enabled(full)).clicked() {
                self.actions.push(Action::Ask(Confirm::EmptyTrash));
            }
        } else {
            let scan = crate::i18n::tr("Numériser un document (photo, scan ou PDF) dans une nouvelle note");
            let new = crate::i18n::tr("Nouvelle note (Ctrl+N)");
            let pair = chrome::group(ui, t, &[Tool::new(Symbol::CaptureText, scan), Tool::new(Symbol::Compose, new)]);
            if pair[0].clicked() {
                self.actions.push(Action::PickFiles(Purpose::Scan));
            }
            if pair[1].clicked() {
                self.actions.push(Action::NewNote);
            }
        }
        if ui.ctx().content_rect().width() < 900.0 {
            let places = chrome::tool(ui, t, Tool::new(Symbol::List, crate::i18n::tr("Sections et tags")));
            egui::Popup::menu(&places).show(|ui| self.places_menu(ui, t));
        }
    }

    /// The sidebar as a menu, on a window too narrow for it.
    fn places_menu(&mut self, ui: &mut egui::Ui, t: &Theme) {
        ui.set_min_width(220.0);
        for (symbol, f) in [
            (Symbol::Document, Filter::All),
            (Symbol::Pin, Filter::Pinned),
            (Symbol::Checklist, Filter::Todo),
            (Symbol::Calendar, Filter::Today),
            (Symbol::Tag, Filter::Untagged),
            (Symbol::Archive, Filter::Archive),
            (Symbol::Trash, Filter::Trash),
        ] {
            let label = format!("{}  ({})", f.label(), self.lib.count(&f));
            if menu_item(ui, t, symbol, &label).clicked() {
                self.actions.push(Action::SetFilter(f));
                ui.close();
            }
        }
        ui.separator();
        for tag in self.lib.all_tags() {
            if menu_item(ui, t, Symbol::NumberSign, &tag).clicked() {
                self.actions.push(Action::SetFilter(Filter::Tag(tag)));
                ui.close();
            }
        }
        ui.separator();
        if menu_item(ui, t, Symbol::Gear, crate::i18n::tr("Réglages")).clicked() {
            self.show_settings = true;
            ui.close();
        }
    }

    fn list_menu(&mut self, ui: &mut egui::Ui, t: &Theme) {
        ui.set_min_width(260.0);
        ui.label(egui::RichText::new(crate::i18n::tr("Trier par")).small().color(t.muted));
        let before = self.lib.settings.sort;
        let s = &mut self.lib.settings.sort;
        ui.radio_value(s, SortMode::Modified, crate::i18n::tr("Date de modification"));
        ui.radio_value(s, SortMode::Created, crate::i18n::tr("Date de création"));
        ui.radio_value(s, SortMode::Title, crate::i18n::tr("Titre"));
        if *s != before {
            self.dirty = true;
        }
        ui.separator();
        if chrome::switch(ui, t, &mut self.lib.settings.show_previews, crate::i18n::tr("Afficher les aperçus")) {
            self.dirty = true;
        }
        ui.separator();
        if menu_item(ui, t, Symbol::Document, crate::i18n::tr("Ouvrir un fichier .md… (Ctrl+O)")).clicked() {
            self.actions.push(Action::PickFiles(Purpose::OpenFile));
            ui.close();
        }
        if menu_item(ui, t, Symbol::Download, crate::i18n::tr("Importer des notes (.md, .txt)…")).clicked() {
            self.actions.push(Action::PickFiles(Purpose::Import));
            ui.close();
        }
        chrome::submenu(ui, t, Symbol::Export, crate::i18n::tr("Exporter cette liste"), |ui| {
            for f in export::ALL {
                if ui.button(f.label()).clicked() {
                    let ids = self.lib.visible(&self.filter, &self.query);
                    self.export(ui.ctx(), &ids, f);
                    ui.close();
                }
            }
        });
    }

    fn search_field(&mut self, ui: &mut egui::Ui, t: &Theme) {
        ui.horizontal(|ui| {
            ui.add_space(12.0);
            let w = ui.available_width() - 12.0;
            let (r, _) = ui.allocate_exact_size(Vec2::new(w, 26.0), Sense::hover());
            let id = Id::unique("search-notes");
            let focused = ui.memory(|m| m.has_focus(id));
            let p = ui.painter();
            p.rect_filled(r, 13.0, t.text.gamma_multiply(if t.dark { 0.05 } else { 0.06 }));
            if focused {
                p.rect_stroke(r.expand(1.0), 14.0, Stroke::new(3.0, t.accent), egui::StrokeKind::Outside);
            }
            let icon = Rect::from_center_size(Pos2::new(r.left() + 16.0, r.center().y), Vec2::splat(15.0));
            symbols::paint(p, icon, Symbol::Search, t.muted);
            let clear = !self.query.is_empty();
            let inner = Rect::from_min_max(
                Pos2::new(r.left() + 30.0, r.top()),
                Pos2::new(r.right() - if clear { 28.0 } else { 10.0 }, r.bottom()),
            );
            let mut field = ui.new_child(
                egui::UiBuilder::new().max_rect(inner).layout(Layout::left_to_right(Align::Center)).id_salt("search"),
            );
            let hint = egui::RichText::new(crate::i18n::tr("Rechercher (mots, #tag)")).color(t.muted);
            let resp = field.add(
                egui::TextEdit::singleline(&mut self.query)
                    .id(id)
                    .hint_text(hint)
                    .frame(egui::Frame::NONE)
                    .margin(Margin::ZERO)
                    .align(Align2::LEFT_CENTER)
                    .min_size(Vec2::new(inner.width(), inner.height()))
                    .desired_width(inner.width()),
            );
            textedit::name_field(ui.ctx(), id, crate::i18n::tr("Rechercher"));
            if self.focus_search {
                resp.request_focus();
                self.focus_search = false;
            }
            if resp.changed() {
                let vis = self.lib.visible(&self.filter, &self.query);
                if !self.selected.map(|s| vis.contains(&s)).unwrap_or(false) {
                    self.selected = vis.first().copied();
                }
            }
            // Escape empties the search
            if (resp.has_focus() || resp.lost_focus()) && ui.input(|i| i.key_pressed(Key::Escape)) {
                self.query.clear();
            }
            if clear {
                let at = Rect::from_center_size(Pos2::new(r.right() - 14.0, r.center().y), Vec2::splat(24.0));
                let mut end = ui.new_child(egui::UiBuilder::new().max_rect(at).id_salt("search-clear"));
                if chrome::small(&mut end, t, Symbol::CloseGlyph, crate::i18n::tr("Effacer la recherche")).clicked() {
                    self.query.clear();
                }
            }
        });
    }

    pub(super) fn note_list(&mut self, ui: &mut egui::Ui) {
        let t = self.theme();
        let narrow = ui.ctx().content_rect().width() < 900.0;
        let room = chrome::bar(ui, &t, chrome::Column { first: narrow, last: false, margin: 0.0 });
        let mut bar = ui.new_child(
            egui::UiBuilder::new().max_rect(room).layout(Layout::right_to_left(Align::Center)).id_salt("list-bar"),
        );
        self.list_tools(&mut bar, &t);

        // what the list shows, as the view's title
        ui.horizontal(|ui| {
            ui.add_space(16.0);
            let title = egui::RichText::new(self.filter.label())
                .font(FontId::new(26.0, FontFamily::Name("title".into())))
                .color(t.text);
            ui.add(egui::Label::new(title).truncate());
        });
        ui.add_space(6.0);
        self.search_field(ui, &t);
        ui.add_space(8.0);

        let visible = self.lib.visible(&self.filter, &self.query);
        if visible.is_empty() {
            ui.add_space(60.0);
            ui.vertical_centered(|ui| {
                let msg = if !self.query.is_empty() {
                    crate::i18n::tr("Aucun résultat")
                } else if self.filter == Filter::Trash {
                    crate::i18n::tr("La corbeille est vide")
                } else {
                    crate::i18n::tr("Aucune note")
                };
                ui.label(egui::RichText::new(msg).size(15.0).color(t.muted));
                if self.query.is_empty() && self.filter != Filter::Trash {
                    ui.add_space(6.0);
                    if chrome::button(ui, &t, None, crate::i18n::tr("Créer une note"), true).clicked() {
                        self.actions.push(Action::NewNote);
                    }
                }
            });
            return;
        }

        let previews = self.lib.settings.show_previews;
        let row_h = if previews { 96.0 } else { 46.0 };
        let sort = self.lib.settings.sort;
        egui::ScrollArea::vertical().id_salt("list-scroll").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_space(4.0);
            for id in visible {
                let Some(n) = self.lib.get(id) else { continue };
                let w = ui.available_width();
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, row_h), Sense::click());
                let picked = self.selected == Some(id);
                resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListBoxOption, true, picked, n.title()));
                if resp.clicked() {
                    self.actions.push(Action::Select(id));
                }
                let (trashed, pinned, archived) = (n.trashed, n.pinned, n.archived);
                if ui.is_rect_visible(rect) {
                    let selected = self.selected == Some(id);
                    let p = ui.painter();
                    let inner = rect.shrink2(Vec2::new(8.0, 2.0));
                    let lit = selected && ui.input(|i| i.focused);
                    if selected {
                        p.rect_filled(inner, chrome::ROW_RADIUS, if lit { t.row } else { t.list_selected });
                    } else if resp.hovered() {
                        p.rect_filled(inner, chrome::ROW_RADIUS, t.text.gamma_multiply(0.05));
                    } else {
                        p.hline(
                            (rect.left() + 16.0)..=(rect.right() - 12.0),
                            rect.bottom() - 0.5,
                            Stroke::new(1.0, t.border),
                        );
                    }
                    // (every ink of the row turns with it when it is filled with the accent)
                    let (strong, quiet, tagged) =
                        if lit { (t.row_ink, t.row_ink, t.row_ink) } else { (t.text, t.muted, t.accent_text) };
                    let left = rect.left() + 18.0;
                    let right = rect.right() - 16.0;
                    let mut y = rect.top() + 12.0;
                    // date
                    let date = format_date(match sort {
                        SortMode::Created => n.created,
                        _ => n.modified,
                    });
                    let date_g = p.layout_no_wrap(date, FontId::proportional(11.5), quiet);
                    let date_w = date_g.size().x;
                    p.galley(Pos2::new(right - date_w, y + 3.0), date_g, quiet);
                    // title
                    let mut title = n.title();
                    if title.is_empty() {
                        title = crate::i18n::tr("Nouvelle note").into();
                    }
                    let mut tx = left;
                    if pinned {
                        let at = Rect::from_min_size(Pos2::new(tx - 1.0, y + 2.0), Vec2::splat(14.0));
                        symbols::paint(p, at, Symbol::PinFill, if lit { strong } else { t.accent });
                        tx += 18.0;
                    }
                    let mut job = egui::text::LayoutJob::single_section(
                        title,
                        egui::TextFormat::simple(FontId::new(13.5, FontFamily::Name("bold".into())), strong),
                    );
                    job.wrap.max_width = (right - date_w - 10.0 - tx).max(20.0);
                    job.wrap.max_rows = 1;
                    job.wrap.break_anywhere = true;
                    let g = p.layout_job(job);
                    let title_h = g.size().y;
                    p.galley(Pos2::new(tx, y), g, strong);
                    y += title_h + 4.0;
                    if previews {
                        let preview = n.preview();
                        let preview = if preview.is_empty() {
                            crate::i18n::tr("Pas de texte supplémentaire").to_string()
                        } else {
                            preview
                        };
                        let mut job = egui::text::LayoutJob::single_section(
                            preview,
                            egui::TextFormat::simple(FontId::proportional(12.5), quiet),
                        );
                        job.wrap.max_width = right - left;
                        job.wrap.max_rows = 2;
                        let g = p.layout_job(job);
                        p.galley(Pos2::new(left, y), g, quiet);
                        // footer: todo progress and tags
                        let fy = rect.bottom() - 22.0;
                        let mut fx = left;
                        let (done, total) = self.lib.todos_of(n);
                        if total > 0 {
                            let col = if done == total { tagged } else { quiet };
                            let at = Rect::from_min_size(Pos2::new(fx - 1.0, fy), Vec2::splat(13.0));
                            symbols::paint(p, at, Symbol::Checklist, col);
                            fx += 16.0;
                            let g = p.layout_no_wrap(format!("{done}/{total}"), FontId::proportional(11.0), col);
                            let gw = g.size().x;
                            p.galley(Pos2::new(fx, fy), g, col);
                            fx += gw + 12.0;
                        }
                        for tag in self.lib.tags_of(n).iter().take(3) {
                            let g = p.layout_no_wrap(format!("#{tag}"), FontId::proportional(11.0), tagged);
                            let gw = g.size().x;
                            if fx + gw + 4.0 > right {
                                break;
                            }
                            p.rect_filled(
                                Rect::from_min_size(
                                    Pos2::new(fx - 4.0, fy - 1.5),
                                    Vec2::new(gw + 8.0, g.size().y + 3.0),
                                ),
                                5.0,
                                if lit { t.row_ink.gamma_multiply(0.16) } else { t.tag_bg },
                            );
                            p.galley(Pos2::new(fx, fy), g, tagged);
                            fx += gw + 14.0;
                        }
                    }
                }
                resp.context_menu(|ui| {
                    Self::note_menu(ui, &t, &mut self.actions, id, trashed, pinned, archived);
                });
            }
            ui.add_space(20.0);
        });
    }

    pub(super) fn note_menu(
        ui: &mut egui::Ui,
        t: &Theme,
        actions: &mut Vec<Action>,
        id: u64,
        trashed: bool,
        pinned: bool,
        archived: bool,
    ) {
        ui.set_min_width(230.0);
        let mut item = |ui: &mut egui::Ui, symbol, label, action| {
            if menu_item(ui, t, symbol, label).clicked() {
                actions.push(action);
                ui.close();
            }
        };
        use crate::i18n::tr;
        if trashed {
            item(ui, Symbol::Restore, tr("Restaurer"), Action::Restore(id));
            item(ui, Symbol::CloseGlyph, tr("Effacer pour de bon"), Action::Ask(Confirm::DeleteForever(id)));
            return;
        }
        if pinned {
            item(ui, Symbol::PinFill, tr("Désépingler"), Action::TogglePin(id));
        } else {
            item(ui, Symbol::Pin, tr("Épingler"), Action::TogglePin(id));
        }
        item(ui, Symbol::Copy, tr("Dupliquer"), Action::Duplicate(id));
        item(ui, Symbol::Document, tr("Copier le texte"), Action::CopyText(id));
        item(ui, Symbol::Paperclip, tr("Joindre un document…"), Action::AttachTo(id));
        item(ui, Symbol::Paintbrush, tr("Nouveau croquis dans la note"), Action::NewSketch(id));
        chrome::submenu(ui, t, Symbol::Export, tr("Exporter"), |ui| {
            for f in export::ALL {
                if ui.button(f.label()).clicked() {
                    actions.push(Action::Export(id, f));
                    ui.close();
                }
            }
        });
        let mut item = |ui: &mut egui::Ui, symbol, label, action| {
            if menu_item(ui, t, symbol, label).clicked() {
                actions.push(action);
                ui.close();
            }
        };
        item(ui, Symbol::Printer, tr("Imprimer…"), Action::Print(id));
        ui.separator();
        item(ui, Symbol::Archive, if archived { tr("Désarchiver") } else { tr("Archiver") }, Action::ToggleArchive(id));
        item(ui, Symbol::Trash, tr("Mettre à la corbeille"), Action::Trash(id));
    }
}
