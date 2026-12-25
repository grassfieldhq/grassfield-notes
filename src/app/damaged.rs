//! What the window shows when the library cannot be read (see `rescue`), and when a change
//! cannot be saved: said plainly, with a way out, and nothing written over the notes.

use super::*;
use crate::i18n::{tr, trf, trn};
use crate::rescue;

/// `window.contentWidth` of a message: a comfortable line
const WIDTH: f32 = 480.0;

enum Answer {
    Restore,
    Again,
    Folder,
    Fresh,
}

/// "2026-12-24" as the interface writes a day.
fn day_label(day: &str) -> String {
    let Ok(d) = chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d") else { return day.to_string() };
    model::format_day(d)
}

impl GrassApp {
    pub(super) fn damaged_screen(&mut self, ui: &mut egui::Ui) {
        let t = self.theme();
        let Some(d) = &self.damaged else { return };
        let mut answer = None;
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(t.editor_bg).inner_margin(Margin::symmetric(24, 0)))
            .show(ui, |ui| {
                chrome::bar(ui, &t, chrome::Column { first: true, last: true, margin: 24.0 });
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    let side = ((ui.available_width() - WIDTH) / 2.0).max(0.0);
                    ui.add_space((ui.available_height() * 0.12).max(12.0));
                    ui.horizontal_top(|ui| {
                        ui.add_space(side);
                        ui.vertical(|ui| {
                            ui.set_max_width(WIDTH);
                            let (title, what) = if d.present {
                                (
                                    tr("Vos notes n’ont pas pu être lues"),
                                    tr("Le fichier qui les contient est abîmé, ou l’ordinateur n’arrive pas à le lire. Rien n’a été effacé, et rien ne sera écrit avant votre réponse."),
                                )
                            } else {
                                (
                                    tr("Le fichier de vos notes a disparu"),
                                    tr("Il n’est plus à sa place. Rien ne sera écrit avant votre réponse."),
                                )
                            };
                            let title = egui::RichText::new(title).font(FontId::new(26.0, FontFamily::Name("title".into())));
                            ui.label(title.color(t.text));
                            ui.add_space(10.0);
                            ui.label(egui::RichText::new(what).size(14.0).color(t.text));
                            ui.add_space(8.0);
                            let n = d.count();
                            let found = match &d.copy_of {
                                _ if n == 0 => tr("Aucune note n’a pu être retrouvée. Le fichier reste là : une personne qui s’y connaît pourra peut-être le réparer.").to_string(),
                                Some(day) => trn(
                                    n,
                                    "{n} note peut être retrouvée, avec l’aide de la copie du {day}.",
                                    "{n} notes peuvent être retrouvées, avec l’aide de la copie du {day}.",
                                    &[("day", &day_label(day))],
                                ),
                                None => trn(
                                    n,
                                    "{n} note peut être retrouvée dans ce fichier.",
                                    "{n} notes peuvent être retrouvées dans ce fichier.",
                                    &[],
                                ),
                            };
                            let bold = FontId::new(14.0, FontFamily::Name("bold".into()));
                            ui.label(egui::RichText::new(found).font(bold).color(t.text));
                            ui.add_space(16.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                                if n > 0 && chrome::button(ui, &t, None, tr("Retrouver mes notes"), true).clicked() {
                                    answer = Some(Answer::Restore);
                                }
                                if chrome::button(ui, &t, None, tr("Réessayer"), false).clicked() {
                                    answer = Some(Answer::Again);
                                }
                                if chrome::button(ui, &t, None, tr("Ouvrir le dossier"), false).clicked() {
                                    answer = Some(Answer::Folder);
                                }
                                if chrome::button(ui, &t, None, tr("Commencer un carnet neuf"), false).clicked() {
                                    answer = Some(Answer::Fresh);
                                }
                            });
                            ui.add_space(16.0);
                            let kept = if d.present {
                                tr("Quel que soit votre choix, le fichier illisible reste dans le dossier, sous un autre nom.")
                            } else {
                                tr("Quel que soit votre choix, la dernière copie de vos notes reste dans le dossier.")
                            };
                            ui.label(egui::RichText::new(kept).size(12.5).color(t.muted));
                            ui.add_space(4.0);
                            ui.label(egui::RichText::new(trf("Détail : {e}", &[("e", &d.why)])).size(11.5).color(t.muted));
                            ui.add_space(24.0);
                        });
                    });
                });
            });
        let ctx = ui.ctx().clone();
        match answer {
            None => {}
            Some(Answer::Folder) => {
                let _ = crate::platform::reveal(&Library::data_path());
            }
            Some(Answer::Again) => match rescue::open() {
                rescue::Start::Library(lib) => self.take_library(&ctx, *lib),
                rescue::Start::Empty => self.take_library(&ctx, Library::sample()),
                rescue::Start::Damaged(d) => {
                    self.damaged = Some(d);
                    self.notify(&ctx, tr("Vos notes ne peuvent toujours pas être lues."));
                }
            },
            Some(answer) => self.leave_damaged(&ctx, matches!(answer, Answer::Restore)),
        }
    }

    /// Go on, with the notes found or with a new notebook. The unreadable file is put aside
    /// first: when even that fails, nothing is written and the question stays.
    fn leave_damaged(&mut self, ctx: &egui::Context, restore: bool) {
        let Some(mut d) = self.damaged.take() else { return };
        let mut aside = None;
        if d.present {
            match rescue::set_aside() {
                Ok(p) => aside = Some(p),
                Err(e) => {
                    self.notify(ctx, trf("Le fichier illisible n’a pas pu être mis de côté : {e}", &[("e", &e)]));
                    self.damaged = Some(d);
                    return;
                }
            }
        }
        let found = d.found.take().filter(|_| restore);
        let restored = found.is_some();
        if !restored {
            if let Some(p) = rescue::hold_last_copy() {
                aside.get_or_insert(p);
            }
        }
        self.take_library(ctx, found.unwrap_or_else(Library::sample));
        self.save_now();
        let name = aside.and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string())).unwrap_or_default();
        let said = match (restored, name.is_empty()) {
            (true, true) => tr("Vos notes sont de retour.").to_string(),
            (true, false) => {
                trf("Vos notes sont de retour. Le fichier illisible s’appelle maintenant {name}.", &[("name", &name)])
            }
            (false, true) => return,
            (false, false) => trf("Vos anciennes notes restent dans le fichier {name}.", &[("name", &name)]),
        };
        self.notify(ctx, said);
    }

    /// This library is the one of the window from now on, and is saved.
    fn take_library(&mut self, ctx: &egui::Context, lib: Library) {
        self.damaged = None;
        self.persist = true;
        self.lib = lib;
        self.filter = Filter::All;
        self.query.clear();
        self.selected = self.lib.visible(&Filter::All, "").first().copied();
        self.layout_cache = None;
        self.line_cache = Default::default();
        self.thumbs = attach::Thumbs::default();
        ctx.request_repaint();
    }

    /// The line that stays over the notes while a change could not be saved.
    pub(super) fn unsaved_banner(&mut self, ui: &mut egui::Ui) {
        let Some(e) = self.save_error.clone() else { return };
        let t = self.theme();
        let mut again = false;
        egui::Panel::top("unsaved-banner")
            .frame(egui::Frame::new().fill(t.highlight_bg.gamma_multiply(0.6)).inner_margin(Margin::symmetric(16, 6)))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        again = chrome::button(ui, &t, None, tr("Réessayer"), false).clicked();
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            let said = trf("Vos dernières modifications ne sont pas enregistrées : {e}", &[("e", &e)]);
                            ui.add(egui::Label::new(egui::RichText::new(said).color(t.text).size(12.5)).wrap());
                        });
                    });
                });
            });
        if again {
            self.save_now();
        }
    }

    /// The window is asked to close while the last changes are not on the disk.
    pub(super) fn unsaved_window(&mut self, ctx: &egui::Context) {
        if !self.quit_unsaved {
            return;
        }
        let t = self.theme();
        let (mut again, mut leave, mut stay) = (false, false, false);
        egui::Modal::new(Id::unique("quit-unsaved")).show(ctx, |ui| {
            ui.set_max_width(WIDTH);
            let bold = FontId::new(16.0, FontFamily::Name("bold".into()));
            ui.label(
                egui::RichText::new(tr("Vos dernières modifications n’ont pas pu être enregistrées"))
                    .font(bold)
                    .color(t.text),
            );
            ui.add_space(4.0);
            let why = self.save_error.clone().unwrap_or_default();
            ui.label(
                egui::RichText::new(trf("Le disque est peut-être plein, ou protégé. Détail : {e}", &[("e", &why)]))
                    .color(t.muted),
            );
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                again = chrome::button(ui, &t, None, tr("Réessayer"), true).clicked();
                stay = chrome::button(ui, &t, None, tr("Annuler"), false).clicked();
                leave = chrome::button(ui, &t, None, tr("Fermer sans enregistrer"), false).clicked();
            });
        });
        if again {
            self.save_now();
            if !self.dirty {
                self.quit_unsaved = false;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        } else if leave {
            self.quit_unsaved = false;
            self.quit_confirmed = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else if stay {
            self.quit_unsaved = false;
        }
    }
}
