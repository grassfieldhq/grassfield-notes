//! Right side: formatting toolbar and the live-styled Markdown editor.

use super::*;
use crate::symbols::{self, Symbol};
use chrome::Tool;

impl GrassApp {
    fn char_to_byte(s: &str, ci: usize) -> usize {
        s.char_indices().nth(ci).map(|(b, _)| b).unwrap_or(s.len())
    }

    fn byte_to_char(s: &str, b: usize) -> usize {
        s[..b.min(s.len())].chars().count()
    }

    fn current_range(&self, text: &str) -> (usize, usize) {
        let n = text.chars().count();
        let (a, b) = self.cursor.unwrap_or((n, n));
        (a.min(n), b.min(n))
    }

    /// Wrap the current selection with markers like `**`.
    pub(super) fn wrap_selection(&mut self, prefix: &str, suffix: &str, placeholder: &str) {
        let Some(id) = self.selected else { return };
        let Some(text) = self.lib.get(id).map(|n| n.text.clone()) else { return };
        let (a, b) = self.current_range(&text);
        let Some(note) = self.lib.get_mut(id) else { return };
        let ba = Self::char_to_byte(&note.text, a);
        let bb = Self::char_to_byte(&note.text, b);
        let pl = prefix.chars().count();
        if a == b {
            let ins = format!("{prefix}{placeholder}{suffix}");
            note.text.insert_str(ba, &ins);
            let ph = placeholder.chars().count();
            self.pending_cursor = Some((a + pl, a + pl + ph));
        } else {
            let sl = suffix.chars().count();
            let selected = &note.text[ba..bb];
            // "*" must not match one star of a "**" bold marker
            let lone_star_ok =
                |before: &str, after: &str| prefix != "*" || (!before.ends_with("**") && !after.starts_with("**"));
            let around = note.text[..ba].ends_with(prefix)
                && note.text[bb..].starts_with(suffix)
                && lone_star_ok(&note.text[..ba], &note.text[bb..]);
            let inside = selected.len() >= prefix.len() + suffix.len()
                && selected.starts_with(prefix)
                && selected.ends_with(suffix)
                && (prefix != "*" || (!selected.starts_with("**") && !selected.ends_with("**")));
            if around {
                // markers just outside the selection: remove them
                note.text.replace_range(bb..bb + suffix.len(), "");
                note.text.replace_range(ba - prefix.len()..ba, "");
                self.pending_cursor = Some((a - pl, b - pl));
            } else if inside && b - a >= pl + sl {
                // the selection includes the markers: remove them
                note.text.replace_range(bb - suffix.len()..bb, "");
                note.text.replace_range(ba..ba + prefix.len(), "");
                self.pending_cursor = Some((a, b - pl - sl));
            } else {
                note.text.insert_str(bb, suffix);
                note.text.insert_str(ba, prefix);
                self.pending_cursor = Some((a + pl, b + pl));
            }
        }
        note.modified = now();
        self.focus_editor = true;
        self.dirty = true;
    }

    /// Toggle a prefix (heading, list, quote, todo) on the selected lines.
    pub(super) fn line_prefix(&mut self, prefix: &str) {
        let Some(id) = self.selected else { return };
        let Some(text) = self.lib.get(id).map(|n| n.text.clone()) else { return };
        let (a, b) = self.current_range(&text);
        let Some(note) = self.lib.get_mut(id) else { return };
        let ba = Self::char_to_byte(&note.text, a);
        let bb = Self::char_to_byte(&note.text, b);
        let start = note.text[..ba].rfind('\n').map(|x| x + 1).unwrap_or(0);
        let end = note.text[bb..].find('\n').map(|x| bb + x).unwrap_or(note.text.len());
        let block = note.text[start..end].to_string();
        let new_block = toggle_prefix(&block, prefix);
        let single = !block.contains('\n');
        note.text.replace_range(start..end, &new_block);
        let start_c = Self::byte_to_char(&note.text, start);
        let end_c = start_c + new_block.chars().count();
        if single {
            self.pending_cursor = Some((end_c, end_c));
        } else {
            self.pending_cursor = Some((start_c, end_c));
        }
        note.modified = now();
        self.focus_editor = true;
        self.dirty = true;
    }

    fn insert_text(&mut self, s: &str) {
        let Some(id) = self.selected else { return };
        let Some(text) = self.lib.get(id).map(|n| n.text.clone()) else { return };
        let (a, b) = self.current_range(&text);
        let Some(note) = self.lib.get_mut(id) else { return };
        let ba = Self::char_to_byte(&note.text, a);
        let bb = Self::char_to_byte(&note.text, b);
        note.text.replace_range(ba..bb, s);
        let c = a + s.chars().count();
        self.pending_cursor = Some((c, c));
        note.modified = now();
        self.focus_editor = true;
        self.dirty = true;
    }

    pub(super) fn toggle_todo_at_line(text: &mut String, line_start: usize) -> bool {
        let rest = &text[line_start..];
        let indent = rest.len() - rest.trim_start_matches([' ', '\t']).len();
        let p = line_start + indent;
        let r = &text[p..];
        if r.starts_with("- [ ]") || r.starts_with("* [ ]") {
            text.replace_range(p + 3..p + 4, "x");
            true
        } else if r.starts_with("- [x]") || r.starts_with("- [X]") || r.starts_with("* [x]") || r.starts_with("* [X]") {
            text.replace_range(p + 3..p + 4, " ");
            true
        } else {
            false
        }
    }

    /// Formatting buttons, group by group: (face, tooltip, menu name).
    fn format_items() -> [Vec<(chrome::Face<'static>, &'static str, &'static str)>; 3] {
        use crate::i18n::tr;
        use chrome::Face::{Symbol as Icon, Text};
        [
            vec![
                (Text("H1"), tr("Titre 1"), tr("Titre 1")),
                (Text("H2"), tr("Titre 2"), tr("Titre 2")),
                (Text("H3"), tr("Titre 3"), tr("Titre 3")),
            ],
            vec![
                (Icon(Symbol::Bold), tr("Gras (Ctrl+B)"), tr("Gras")),
                (Icon(Symbol::Italic), tr("Italique (Ctrl+I)"), tr("Italique")),
                (Icon(Symbol::Strikethrough), tr("Barré (Ctrl+Maj+X)"), tr("Barré")),
                (Icon(Symbol::Highlight), tr("Surligner (Ctrl+Maj+H)"), tr("Surligner")),
                (Icon(Symbol::Code), tr("Code en ligne"), tr("Code en ligne")),
            ],
            vec![
                (Icon(Symbol::List), tr("Liste à puces"), tr("Liste à puces")),
                (Icon(Symbol::Checklist), tr("Liste de tâches (Ctrl+Entrée pour cocher)"), tr("Liste de tâches")),
                (Icon(Symbol::Quote), tr("Citation"), tr("Citation")),
                (Icon(Symbol::Link), tr("Lien vers une note [[…]] (Ctrl+K)"), tr("Lien vers une note")),
                (Icon(Symbol::Divider), tr("Séparateur"), tr("Séparateur")),
                (Icon(Symbol::NumberSign), tr("Ajouter un tag"), tr("Ajouter un tag")),
                (
                    Icon(Symbol::Table),
                    tr("Insérer un tableau (Tab pour passer à la case suivante)"),
                    tr("Insérer un tableau"),
                ),
            ],
        ]
    }

    pub(super) fn apply_format(&mut self, i: usize) {
        match i {
            0 => self.line_prefix("# "),
            1 => self.line_prefix("## "),
            2 => self.line_prefix("### "),
            3 => self.wrap_selection("**", "**", crate::i18n::tr("gras")),
            4 => self.wrap_selection("*", "*", crate::i18n::tr("italique")),
            5 => self.wrap_selection("~~", "~~", crate::i18n::tr("barré")),
            6 => self.wrap_selection("==", "==", crate::i18n::tr("surligné")),
            7 => self.wrap_selection("`", "`", crate::i18n::tr("code")),
            8 => self.line_prefix("- "),
            9 => self.line_prefix("- [ ] "),
            10 => self.line_prefix("> "),
            11 => self.wrap_selection("[[", "]]", crate::i18n::tr("Titre de la note")),
            12 => self.insert_text("\n---\n"),
            13 => self.wrap_selection("#", "", crate::i18n::tr("tag")),
            _ => self.insert_table(),
        }
    }

    /// A small table after the line of the caret, its first head selected.
    fn insert_table(&mut self) {
        let Some(id) = self.selected else { return };
        let at = self.cursor;
        let Some(note) = self.lib.get_mut(id) else { return };
        let caret = at.map_or(usize::MAX, |(_, b)| b);
        let heads = [1, 2].map(|n| crate::i18n::trf("Colonne {n}", &[("n", &n)]));
        let edit = crate::table::insert(&note.text, caret, &[&heads[0], &heads[1]]);
        note.text.replace_range(edit.range, &edit.insert);
        note.modified = now();
        self.pending_cursor = Some(edit.select);
        self.focus_editor = true;
        self.dirty = true;
    }

    fn editor_toolbar(&mut self, ui: &mut egui::Ui) {
        let t = self.theme();
        let room = chrome::bar(ui, &t, chrome::Column { first: self.focus_mode, last: !self.show_info, margin: 0.0 });
        let mut bar = ui.new_child(
            egui::UiBuilder::new().max_rect(room).layout(Layout::left_to_right(Align::Center)).id_salt("bar"),
        );
        let ui = &mut bar;
        ui.spacing_mut().item_spacing.x = 8.0;
        let columns = if self.focus_mode {
            crate::i18n::tr("Afficher les colonnes (Ctrl+Maj+F)")
        } else {
            crate::i18n::tr("Mode concentration (Ctrl+Maj+F)")
        };
        if chrome::tool(ui, &t, Tool::new(Symbol::Sidebar, columns).on(self.focus_mode)).clicked() {
            self.focus_mode = !self.focus_mode;
        }
        let note = self.selected.and_then(|id| self.lib.get(id)).map(|n| (n.id, n.trashed, n.pinned, n.archived));
        let open = self.can_edit() && note.is_some_and(|n| !n.1);
        // the note's own buttons, on the right, take their place first
        // (all of them are in the "more" menu too, which is what stays on the narrowest editor)
        let wide = ui.available_width() >= chrome::group_width(6) + 8.0;
        let right =
            chrome::group_width(if note.is_some_and(|n| !n.1) && wide { 5 } else { 1 + usize::from(note.is_some()) });
        // On narrow editors only the most used buttons stay visible; the rest go in a menu
        // so the toolbar never pushes the note's buttons out of view.
        let groups = Self::format_items();
        let all: f32 = groups.iter().map(|g| chrome::group_width(g.len()) + 8.0).sum();
        let left = ui.available_width() - right - 8.0;
        let mut picked: Option<usize> = None;
        const KEPT: [usize; 4] = [0, 3, 4, 9];
        if left >= all {
            let mut first = 0;
            for g in &groups {
                let tools: Vec<Tool> = g
                    .iter()
                    .map(|(face, tip, _)| Tool { face: *face, tip, on: false, toggles: false, enabled: open })
                    .collect();
                let clicked = chrome::group(ui, &t, &tools).iter().position(|r| r.clicked());
                picked = picked.or(clicked.map(|k| first + k));
                first += g.len();
            }
        } else {
            let flat: Vec<_> = groups.iter().flatten().collect();
            let kept: &[usize] = if left >= chrome::group_width(5) { &KEPT } else { &[] };
            let mut tools: Vec<Tool> = kept
                .iter()
                .map(|k| Tool { face: flat[*k].0, tip: flat[*k].1, on: false, toggles: false, enabled: open })
                .collect();
            tools.push(Tool::text("Aa", crate::i18n::tr("Mise en forme")).enabled(open));
            let answers = chrome::group(ui, &t, &tools);
            picked = answers[..kept.len()].iter().position(|r| r.clicked()).map(|k| kept[k]);
            egui::Popup::menu(&answers[kept.len()]).show(|ui| {
                ui.set_min_width(220.0);
                for (i, (_, tip, name)) in flat.iter().enumerate() {
                    if !kept.contains(&i) && ui.button(*name).on_hover_text(*tip).clicked() {
                        picked = Some(i);
                        ui.close();
                    }
                }
            });
        }
        if let Some(i) = picked {
            self.apply_format(i);
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let info = Tool::new(Symbol::Info, crate::i18n::tr("Infos sur la note (Ctrl+Maj+I)")).on(self.show_info);
            let more = Tool::new(Symbol::MoreCircle, crate::i18n::tr("Autres actions"));
            let Some((id, trashed, pinned, archived)) = note else {
                if chrome::tool(ui, &t, info).clicked() {
                    self.show_info = !self.show_info;
                }
                return;
            };
            let mut tools = Vec::with_capacity(5);
            if !trashed && wide {
                let pin = if pinned {
                    crate::i18n::tr("Désépingler")
                } else {
                    crate::i18n::tr("Épingler en haut de la liste")
                };
                tools.push(Tool::new(if pinned { Symbol::PinFill } else { Symbol::Pin }, pin).on(pinned));
                tools.push(Tool::new(Symbol::Paintbrush, crate::i18n::tr("Nouveau croquis dans la note")));
                tools.push(Tool::new(Symbol::Paperclip, crate::i18n::tr("Joindre un document, une image ou un PDF")));
            }
            tools.push(more);
            tools.push(info);
            let n = tools.len();
            let answers = chrome::group(ui, &t, &tools);
            if answers[n - 1].clicked() {
                self.show_info = !self.show_info;
            }
            egui::Popup::menu(&answers[n - 2])
                .show(|ui| Self::note_menu(ui, &t, &mut self.actions, id, trashed, pinned, archived));
            if !trashed && wide {
                if answers[0].clicked() {
                    self.actions.push(Action::TogglePin(id));
                }
                if answers[1].clicked() {
                    self.actions.push(Action::NewSketch(id));
                }
                if answers[2].clicked() {
                    self.actions.push(Action::AttachTo(id));
                }
            }
        });
    }

    pub(super) fn editor(&mut self, ui: &mut egui::Ui) {
        let t = self.theme();
        let ctx = ui.ctx().clone();
        self.editor_toolbar(ui);

        let Some(id) = self.selected.filter(|id| self.lib.get(*id).is_some()) else {
            ui.add_space(ui.available_height() * 0.35);
            ui.vertical_centered(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::new(60.0, 60.0), Sense::hover());
                symbols::paint(ui.painter(), r.shrink(8.0), Symbol::Document, t.faint);
                ui.add_space(10.0);
                ui.label(egui::RichText::new(crate::i18n::tr("Aucune note sélectionnée")).size(17.0).color(t.muted));
                ui.add_space(6.0);
                if chrome::button(ui, &t, Some(Symbol::Compose), crate::i18n::tr("Nouvelle note"), true).clicked() {
                    self.actions.push(Action::NewNote);
                }
            });
            return;
        };
        // a cursor position only makes sense for the note it came from
        if self.cursor_note != Some(id) {
            self.cursor_note = Some(id);
            self.cursor = None;
        }

        let trashed = self.lib.get(id).map(|n| n.trashed).unwrap_or(false);
        // shown but not changed: in the trash, or in a second window
        let locked = trashed || !self.can_edit();
        if trashed {
            egui::Frame::new().fill(t.highlight_bg.gamma_multiply(0.5)).inner_margin(Margin::symmetric(16, 8)).show(
                ui,
                |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(crate::i18n::tr("Cette note est dans la corbeille.")).color(t.text),
                        );
                        if ui.button(crate::i18n::tr("Restaurer")).clicked() {
                            self.actions.push(Action::Restore(id));
                        }
                        if ui.button(crate::i18n::tr("Effacer pour de bon")).clicked() {
                            self.actions.push(Action::Ask(Confirm::DeleteForever(id)));
                        }
                    });
                },
            );
        }

        // status bar at the bottom
        let (words, chars, modified) =
            self.lib.get(id).map(|n| (word_count(&n.text), n.text.chars().count(), n.modified)).unwrap_or((0, 0, 0));
        egui::Panel::bottom("status")
            .frame(egui::Frame::new().fill(t.editor_bg).inner_margin(Margin::symmetric(16, 6)))
            .show_separator_line(false)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let mins = ((words as f32) / 200.0).ceil().max(1.0) as usize;
                    ui.label(
                        egui::RichText::new(format!(
                            "{} · {} · {}",
                            crate::i18n::trn(words, "{n} mot", "{n} mots", &[]),
                            crate::i18n::trn(chars, "{n} caractère", "{n} caractères", &[]),
                            crate::i18n::trf("{mins} min de lecture", &[("mins", &mins)]),
                        ))
                        .size(11.5)
                        .color(t.muted),
                    );
                    if ui.available_width() < 190.0 {
                        return;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new(crate::i18n::trf(
                                "Modifiée le {0}",
                                &[("0", &format_full_date(modified) as &dyn std::fmt::Display)],
                            ))
                            .size(11.5)
                            .color(t.muted),
                        );
                    });
                });
            });

        self.attachments_bar(ui, id, locked);

        let settings = self.lib.settings.clone();
        // pictures shown inside the text: (file name, texture, is it an editable sketch)
        let pics: Vec<(String, egui::TextureHandle, bool)> = {
            let atts = self.lib.get(id).map(|n| n.attachments.clone()).unwrap_or_default();
            atts.iter()
                .filter_map(|a| {
                    let tex = self.thumbs.get(&ctx, id, a)?;
                    let sk = crate::sketch::sidecar(&Library::attachment_dir(id).join(&a.name)).exists();
                    Some((a.name.clone(), tex, sk))
                })
                .collect()
        };
        let mut open_pic: Option<(String, bool)> = None;
        let mut style = MdStyle {
            images: Default::default(),
            hide_markup: false,
            theme: t,
            size: settings.font_size,
            font: settings.editor_font,
            dim_markup: settings.dim_markup,
            spacing: settings.line_spacing,
            letter: markdown::letter_width(&ctx, settings.font_size),
            code_height: markdown::code_height(&ctx, settings.font_size),
        };
        let editor_id = Id::unique(("note-editor", id));
        if let Some((a, b)) = self.pending_cursor.take() {
            let mut state = egui::text_edit::TextEditState::load(&ctx, editor_id).unwrap_or_default();
            state.cursor.set_char_range(Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(a),
                egui::text::CCursor::new(b),
            )));
            state.store(&ctx, editor_id);
            self.cursor = Some((a, b));
        }

        let mut changed = false;
        let mut clicked_box: Option<usize> = None;
        let mut ctrl_click: Option<usize> = None;
        let mut toggle_line_at: Option<usize> = None;
        // Ctrl+Enter toggles the to-do on the cursor line. It is taken before the editor
        // runs so it never also inserts a new line.
        if ctx.memory(|m| m.has_focus(editor_id)) && !locked {
            let ce = ctx.input_mut(|i| i.consume_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND, Key::Enter)));
            if ce {
                if let Some(text) = self.lib.get(id).map(|n| n.text.clone()) {
                    let (a, _) = self.current_range(&text);
                    toggle_line_at = Some(Self::char_to_byte(&text, a));
                }
            }
            // Tab goes from cell to cell in a table
            if let Some((at, _)) = self.cursor {
                if let Some(note) = self.lib.get_mut(id) {
                    if let Some(cell) = textedit::table_tab(&ctx, editor_id, &mut note.text, at) {
                        note.modified = now();
                        self.cursor = Some(cell);
                        self.mark_dirty(&ctx);
                    }
                }
            }
            // Return on a list line continues the list (or ends it on an empty item); Shift+Return stays a plain new line.
            // Only when Return is the frame's one edit: the caret is last frame's, so text typed in the same frame
            // (fast typing) would land after the new marker; then Return stays plain for that frame.
            let plain_return = ctx.input(|i| {
                i.modifiers.is_none()
                    && i.num_presses(Key::Enter) == 1
                    && !i
                        .events
                        .iter()
                        .any(|e| matches!(e, egui::Event::Text(_) | egui::Event::Paste(_) | egui::Event::Ime(_)))
            });
            let caret = self.cursor.filter(|(a, b)| a == b).map(|(a, _)| a);
            if let (true, Some(caret)) = (plain_return, caret) {
                let edit = self.lib.get(id).and_then(|n| textedit::list_return(&n.text, caret));
                if let Some(edit) = edit {
                    ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
                    if let Some(note) = self.lib.get_mut(id) {
                        note.text.replace_range(edit.range, &edit.insert);
                        note.modified = now();
                    }
                    let mut state = egui::text_edit::TextEditState::load(&ctx, editor_id).unwrap_or_default();
                    let c = egui::text::CCursor::new(edit.caret);
                    state.cursor.set_char_range(Some(egui::text::CCursorRange::one(c)));
                    state.store(&ctx, editor_id);
                    self.cursor = Some((edit.caret, edit.caret));
                    self.mark_dirty(&ctx);
                }
            }
        }
        // A picture pasted with Ctrl+V (an image and no text on the clipboard) goes into the note, as a dropped one.
        let pasted_image =
            if ctx.memory(|m| m.has_focus(editor_id)) && !locked { textedit::take_pasted_image(&ctx) } else { None };
        // the selection before this frame, for a right-click that lands on it
        let selection_before = textedit::saved_selection(&ctx, editor_id);
        let focus_editor = std::mem::take(&mut self.focus_editor);
        let mut new_cursor = None;
        let style_key = (
            t.editor_bg,
            t.accent,
            settings.font_size.to_bits(),
            settings.editor_font as u8,
            settings.dim_markup,
            settings.line_spacing.to_bits(),
        );
        let cache = &mut self.layout_cache;
        let lines = &mut self.line_cache;
        let view = ui.available_height();
        egui::ScrollArea::vertical().id_salt(("editor-scroll", id)).auto_shrink([false, false]).show(ui, |ui| {
            // (under the text and its margins: a click there writes too)
            let blank = ui.interact(ui.clip_rect(), editor_id.with("blank"), Sense::CLICK);
            // keep comfortable margins, and shrink them on narrow windows
            let avail = ui.available_width();
            let pad = if avail < 520.0 { 16.0 } else { 40.0 };
            let w = settings.line_width.min(avail - 2.0 * pad).max(120.0);
            let side = ((avail - w) / 2.0).max(pad.min(avail / 2.0));
            ui.add_space(28.0);
            // room for each inline picture: as wide as the text at most, never taller than 420
            let pic_size = |tex: &egui::TextureHandle| overlay::pic_size(tex, w);
            let mut img_key = 0u64;
            for (name, tex, _) in &pics {
                let h = pic_size(tex).y + 16.0;
                style.images.insert(name.clone(), h);
                img_key = img_key.wrapping_mul(31).wrapping_add(h.to_bits() as u64 ^ name.len() as u64);
            }
            ui.horizontal(|ui| {
                ui.add_space(side);
                let Some(note) = self.lib.notes.iter_mut().find(|n| n.id == id) else { return };
                // Styling the whole note is the costly part, so reuse it while nothing changed.
                let mut layouter = |ui: &egui::Ui, buf: &dyn egui::TextBuffer, wrap: f32| {
                    use std::hash::{Hash, Hasher};
                    let mut h = std::collections::hash_map::DefaultHasher::new();
                    buf.as_str().hash(&mut h);
                    wrap.to_bits().hash(&mut h);
                    style_key.hash(&mut h);
                    img_key.hash(&mut h);
                    let key = h.finish();
                    let job = match cache {
                        Some((k, job)) if *k == key => job.clone(),
                        _ => {
                            let job = markdown::layout_job_cached(buf.as_str(), &style, wrap, lines);
                            *cache = Some((key, job.clone()));
                            job
                        }
                    };
                    ui.fonts_mut(|f| f.layout_job(job))
                };
                // (what the margins and the spacing leave: a short note does not scroll)
                let min_h = (view - 28.0 - 40.0 - 16.0).max(200.0);
                let out = if locked {
                    // a note in the trash is read-only, but its text can still be selected and copied
                    let mut ro: &str = note.text.as_str();
                    egui::TextEdit::multiline(&mut ro)
                        .id(editor_id)
                        .frame(egui::Frame::NONE)
                        .desired_width(w)
                        .min_size(Vec2::new(w, min_h))
                        .layouter(&mut layouter)
                        .show(ui)
                } else {
                    egui::TextEdit::multiline(&mut note.text)
                        .id(editor_id)
                        .frame(egui::Frame::NONE)
                        .desired_width(w)
                        .min_size(Vec2::new(w, min_h))
                        .lock_focus(true)
                        .hint_text(crate::i18n::tr("Commencez à écrire…"))
                        .layouter(&mut layouter)
                        .show(ui)
                };
                let resp = out.response.response.clone();
                textedit::name_field(&ctx, editor_id, crate::i18n::tr("Texte de la note"));
                if focus_editor {
                    resp.request_focus();
                }
                if resp.changed() {
                    changed = true;
                }
                if let Some(r) = out.cursor_range {
                    let rr = r.as_sorted_char_range();
                    new_cursor = Some((rr.start.0, rr.end.0));
                }
                if !locked {
                    if let Some(at) = textedit::click_in_the_blank(&ctx, &blank, editor_id, &out) {
                        new_cursor = Some((at, at));
                    }
                }
                if let Some(kept) = textedit::keep_selection_on_right_click(&ctx, editor_id, selection_before, &out) {
                    new_cursor = Some(kept);
                }
                textedit::context_menu(&resp, editor_id, !locked, new_cursor.or(selection_before), &note.text);

                // Check boxes, quotes, rules and pictures drawn over the text.
                let galley = out.galley.clone();
                let gpos = out.galley_pos;
                let pointer = resp.interact_pointer_pos();
                let ov = overlay::paint(
                    ui,
                    &overlay::Input {
                        text: &note.text,
                        galley: &galley,
                        gpos,
                        resp: &resp,
                        width: w,
                        font_size: settings.font_size,
                        theme: &t,
                        pics: &pics,
                        editable: !locked,
                    },
                );
                if ov.clicked_box.is_some() {
                    clicked_box = ov.clicked_box;
                }
                if ov.open_pic.is_some() {
                    open_pic = ov.open_pic;
                }
                // Ctrl+click on links and tags
                let cmd_down = ui.input(|i| i.modifiers.command);
                if resp.clicked() && cmd_down {
                    if let Some(p) = pointer {
                        let c = galley.cursor_from_pos(p - gpos);
                        ctrl_click = Some(Self::char_to_byte(&note.text, c.index.0));
                    }
                }
                if resp.hovered() && cmd_down {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if changed {
                    note.modified = now();
                }
            });
            ui.add_space(40.0);
        });
        if new_cursor.is_some() {
            self.cursor = new_cursor;
        }
        if let Some(image) = pasted_image {
            self.paste_image(&ctx, id, &image);
        }
        if let Some((name, is_sketch)) = open_pic {
            self.actions.push(if is_sketch { Action::EditSketch(id, name) } else { Action::EditImage(id, name) });
        }

        if let Some(line_start) = clicked_box {
            if let Some(note) = self.lib.get_mut(id) {
                if Self::toggle_todo_at_line(&mut note.text, line_start) {
                    note.modified = now();
                    changed = true;
                }
            }
        }
        if let Some(b) = toggle_line_at {
            if let Some(note) = self.lib.get_mut(id) {
                let ls = note.text[..b.min(note.text.len())].rfind('\n').map(|x| x + 1).unwrap_or(0);
                if Self::toggle_todo_at_line(&mut note.text, ls) {
                    note.modified = now();
                    changed = true;
                }
            }
        }
        if let Some(b) = ctrl_click {
            if let Some(text) = self.lib.get(id).map(|n| n.text.clone()) {
                self.follow_link(&ctx, id, &text, b);
            }
        }
        if changed {
            self.mark_dirty(&ctx);
        }

        // formatting shortcuts while editing
        if ctx.memory(|m| m.has_focus(editor_id)) && !locked {
            let (b, i, x, h, k) = ctx.input_mut(|inp| {
                (
                    inp.consume_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND, Key::B)),
                    inp.consume_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND, Key::I)),
                    inp.consume_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::X)),
                    inp.consume_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::H)),
                    inp.consume_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND, Key::K)),
                )
            });
            if b {
                self.wrap_selection("**", "**", crate::i18n::tr("gras"));
            }
            if i {
                self.wrap_selection("*", "*", crate::i18n::tr("italique"));
            }
            if x {
                self.wrap_selection("~~", "~~", crate::i18n::tr("barré"));
            }
            if h {
                self.wrap_selection("==", "==", crate::i18n::tr("surligné"));
            }
            if k {
                self.wrap_selection("[[", "]]", crate::i18n::tr("Titre de la note"));
            }
        }
    }

    /// Ctrl+click in a note: open the link or the tag under the pointer.
    fn follow_link(&mut self, ctx: &egui::Context, id: u64, text: &str, byte: usize) {
        use crate::inline::LinkKind;
        if let Some((s, e)) = model::tag_spans_full(text).into_iter().find(|(s, e)| byte >= *s && byte <= *e) {
            self.actions.push(Action::SetFilter(Filter::Tag(text[s + 1..e].to_lowercase())));
            return;
        }
        let Some(link) = crate::inline::link_at(text, byte) else { return };
        let target = link.target;
        if target.is_empty() || target.starts_with('#') {
            return;
        }
        if link.kind == LinkKind::Wiki {
            self.actions.push(Action::OpenTitle(target));
        } else if crate::platform::is_web_link(&target) {
            // notes may come from a synced repository: show the address first
            self.pending_open = Some(OpenRequest::Link(target));
        } else {
            // a document of the note, or another note named like a file
            let name = crate::inline::percent_decode(&target);
            let attached = self.lib.get(id).is_some_and(|n| n.attachments.iter().any(|a| a.name == name));
            let title = name.trim_end_matches(".md").to_string();
            if attached {
                self.actions.push(Action::OpenAttachment(id, name));
            } else if link.kind == LinkKind::Markdown && self.lib.find_by_title(&title).is_some() {
                self.actions.push(Action::OpenTitle(title));
            } else {
                self.notify(ctx, crate::i18n::trf("Ce type de lien n’est pas pris en charge : {0}", &[("0", &target)]));
            }
        }
    }
}

/// The marker a line starts with, after its indentation: a to-do, a bullet, a number, a
/// quote or a heading. Returns its length in bytes.
fn line_marker(rest: &str) -> usize {
    if model::todo_state(rest).is_some() {
        // "- [ ] ", or "- [ ]" at the end of the line
        return if rest[5..].starts_with(' ') { 6 } else { 5 };
    }
    for m in ["- ", "* ", "+ ", "> "] {
        if rest.starts_with(m) {
            return 2;
        }
    }
    let digits = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
    if (1..=9).contains(&digits) && (rest[digits..].starts_with(". ") || rest[digits..].starts_with(") ")) {
        return digits + 2;
    }
    let hashes = rest.bytes().take_while(|b| *b == b'#').count();
    if (1..=6).contains(&hashes) && rest[hashes..].starts_with(' ') {
        return hashes + 1;
    }
    0
}

/// Give every line of a block the same prefix ("# ", "- ", "- [ ] ", "> "), in place of the
/// one it has; or remove it when every line has it already. Indentation is kept for lists,
/// and blank lines between others stay blank.
fn toggle_prefix(block: &str, prefix: &str) -> String {
    let lines: Vec<&str> = block.split('\n').collect();
    let several = lines.len() > 1;
    let has = |rest: &str| {
        if prefix == "- [ ] " {
            return model::todo_state(rest).is_some();
        }
        // a to-do starts with "- " but is not a bullet
        rest.starts_with(prefix) && model::todo_state(rest).is_none()
    };
    let parts: Vec<(&str, &str)> = lines
        .iter()
        .map(|l| {
            let rest = l.trim_start_matches([' ', '\t']);
            (&l[..l.len() - rest.len()], rest)
        })
        .collect();
    let blank = |rest: &str| several && rest.trim().is_empty();
    let all_have = parts.iter().filter(|(_, r)| !blank(r)).all(|(_, r)| has(r));
    let keep_indent = prefix.starts_with("- ");
    let out: Vec<String> = parts
        .iter()
        .map(|(indent, rest)| {
            if blank(rest) {
                return format!("{indent}{rest}");
            }
            let text = &rest[line_marker(rest)..];
            if all_have {
                format!("{indent}{text}")
            } else if keep_indent {
                format!("{indent}{prefix}{text}")
            } else {
                format!("{prefix}{text}")
            }
        })
        .collect();
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::toggle_prefix;

    #[test]
    fn list_buttons_change_one_kind_of_line_into_another() {
        assert_eq!(toggle_prefix("- [ ] x", "- "), "- x");
        assert_eq!(toggle_prefix("- x", "- "), "x");
        assert_eq!(toggle_prefix("- [x] x", "- [ ] "), "x");
        assert_eq!(toggle_prefix("  - x", "- [ ] "), "  - [ ] x");
        assert_eq!(toggle_prefix("  - x", "- "), "  x");
        assert_eq!(toggle_prefix("1. x\n12) y", "- "), "- x\n- y");
        assert_eq!(toggle_prefix("a\n\n- b", "- "), "- a\n\n- b");
        assert_eq!(toggle_prefix("### T", "# "), "# T");
        assert_eq!(toggle_prefix("# T", "# "), "T");
        assert_eq!(toggle_prefix("", "- [ ] "), "- [ ] ");
        assert_eq!(toggle_prefix("- [ ]", "- "), "- ");
        assert_eq!(toggle_prefix("#tag", "- "), "- #tag");
    }
}
