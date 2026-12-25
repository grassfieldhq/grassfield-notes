//! Questions asked before something that cannot be undone, and what is said when the notes
//! cannot be read or saved.

use super::*;
use crate::i18n::{tr, trf};

/// One question: what it says, and its buttons.
struct Question {
    title: String,
    text: String,
    /// (label, answer), the safest one last
    buttons: Vec<(&'static str, Answer)>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Answer {
    Yes,
    /// a second way to go on
    Other,
    Cancel,
}

impl GrassApp {
    fn question(&self, c: &Confirm) -> Option<Question> {
        let title_of = |id: &u64| {
            let t = self.lib.get(*id).map(|n| n.title()).unwrap_or_default();
            if t.is_empty() {
                tr("Nouvelle note").to_string()
            } else {
                t
            }
        };
        let q = |title: String, text: String, yes: &'static str| {
            Some(Question { title, text, buttons: vec![(yes, Answer::Yes), (tr("Annuler"), Answer::Cancel)] })
        };
        match c {
            Confirm::EmptyTrash => {
                let n = self.lib.count(&Filter::Trash);
                if n == 0 {
                    return None;
                }
                q(
                    tr("Vider la corbeille ?").into(),
                    trf("{n} note(s) seront effacées pour de bon.", &[("n", &n)]),
                    tr("Vider"),
                )
            }
            Confirm::DeleteForever(id) => {
                self.lib.get(*id)?;
                q(
                    tr("Effacer cette note pour de bon ?").into(),
                    trf(
                        "« {title} » et ses documents joints seront effacés. Il n'y a pas de retour en arrière.",
                        &[("title", &title_of(id))],
                    ),
                    tr("Effacer pour de bon"),
                )
            }
            Confirm::RemoveAttachment(_, name) => q(
                tr("Retirer ce document ?").into(),
                trf(
                    "« {name} » sera retiré de la note et son fichier effacé. Il n'y a pas de retour en arrière.",
                    &[("name", name)],
                ),
                tr("Retirer"),
            ),
            Confirm::DeleteTag(t) => {
                let n = self.lib.notes_with_tag(t);
                q(
                    trf("Retirer #{t} des notes ?", &[("t", t)]),
                    trf(
                        "#{t} et ses sous-tags seront retirés du texte de {n} note(s). Les notes elles-mêmes restent.",
                        &[("t", t), ("n", &n)],
                    ),
                    tr("Retirer"),
                )
            }
            Confirm::MergeTag(old, new) => q(
                trf("Réunir #{old} et #{new} ?", &[("old", old), ("new", new)]),
                trf(
                    "Le tag #{new} existe déjà. Les notes des deux tags porteront #{new}, sans pouvoir les séparer ensuite.",
                    &[("new", new)],
                ),
                tr("Réunir"),
            ),
            Confirm::SyncErase(n) => Some(Question {
                title: trf("{n} notes ne sont plus dans le dépôt", &[("n", n)]),
                text: tr("Elles ont pu être effacées sur un autre ordinateur, ou le dépôt a été vidé ou remplacé. Rien n'a été changé pour l'instant : que faire de ces notes ici ?").into(),
                buttons: vec![
                    (tr("Les garder et les renvoyer"), Answer::Other),
                    (tr("Les mettre à la corbeille"), Answer::Yes),
                    (tr("Décider plus tard"), Answer::Cancel),
                ],
            }),
            Confirm::LeaveSketch => {
                self.sketcher.as_ref()?;
                Some(Question {
                    title: tr("Garder ce croquis ?").into(),
                    text: tr("Votre dessin n'est pas encore enregistré dans la note.").into(),
                    buttons: vec![
                        (tr("Enregistrer dans la note"), Answer::Other),
                        (tr("Abandonner le dessin"), Answer::Yes),
                        (tr("Continuer à dessiner"), Answer::Cancel),
                    ],
                })
            }
            Confirm::LeaveCrop => {
                self.image_editor.as_ref()?;
                Some(Question {
                    title: tr("Garder ces changements ?").into(),
                    text: tr("Le recadrage n'est pas encore enregistré.").into(),
                    buttons: vec![
                        (tr("Enregistrer"), Answer::Other),
                        (tr("Abandonner"), Answer::Yes),
                        (tr("Continuer"), Answer::Cancel),
                    ],
                })
            }
            Confirm::CropSketch => {
                self.image_editor.as_ref()?;
                q(
                    tr("Recadrer ce croquis ?").into(),
                    tr("Il deviendra une simple image : ses traits ne pourront plus être modifiés.").into(),
                    tr("Recadrer"),
                )
            }
            Confirm::QuitUnsaved => {
                let e = self.save_error.clone()?;
                Some(Question {
                    title: tr("Vos notes ne sont pas enregistrées").into(),
                    text: trf(
                        "L'enregistrement a échoué : {e}\nSi vous fermez maintenant, les derniers changements sont perdus.",
                        &[("e", &e)],
                    ),
                    buttons: vec![
                        (tr("Réessayer"), Answer::Other),
                        (tr("Fermer sans enregistrer"), Answer::Yes),
                        (tr("Annuler"), Answer::Cancel),
                    ],
                })
            }
            Confirm::StartOver => q(
                tr("Commencer un nouveau carnet ?").into(),
                tr("Votre fichier actuel n'est pas effacé : il est renommé et reste dans le même dossier.").into(),
                tr("Commencer un nouveau carnet"),
            ),
        }
    }

    pub(super) fn confirm_window(&mut self, ctx: &egui::Context) {
        let Some(c) = self.confirm.clone() else { return };
        let Some(q) = self.question(&c) else {
            self.confirm = None;
            return;
        };
        let t = self.theme();
        let mut answer = None;
        dialog(ctx, "confirm").show(ctx, |ui| {
            ui.set_max_width(520.0);
            ui.label(
                egui::RichText::new(&q.title).font(FontId::new(16.0, FontFamily::Name("bold".into()))).color(t.text),
            );
            ui.add_space(6.0);
            ui.add(egui::Label::new(egui::RichText::new(&q.text).color(t.muted)).wrap());
            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                for (label, a) in &q.buttons {
                    if ui.button(*label).clicked() {
                        answer = Some(*a);
                    }
                }
            });
            if escape(ui.ctx()) {
                answer = Some(Answer::Cancel);
            }
        });
        let Some(answer) = answer else { return };
        self.confirm = None;
        self.answered(ctx, c, answer);
    }

    fn answered(&mut self, ctx: &egui::Context, c: Confirm, answer: Answer) {
        if answer == Answer::Cancel {
            return;
        }
        let yes = answer == Answer::Yes;
        match c {
            Confirm::EmptyTrash => self.actions.push(Action::EmptyTrash),
            Confirm::DeleteForever(id) => self.actions.push(Action::DeleteForever(id)),
            Confirm::RemoveAttachment(id, name) => self.actions.push(Action::RemoveAttachment(id, name)),
            Confirm::DeleteTag(t) => self.actions.push(Action::DeleteTag(t)),
            Confirm::MergeTag(old, new) => self.apply_rename(ctx, &old, &new),
            Confirm::SyncErase(_) => {
                self.sync_asked = true;
                self.start_sync(ctx, if yes { sync::Mass::Accept } else { sync::Mass::Refuse });
            }
            Confirm::LeaveSketch => match self.sketcher.take() {
                Some(ed) if !yes => self.save_sketch(ctx, ed),
                _ => {}
            },
            Confirm::LeaveCrop => match self.image_editor.take() {
                Some(ed) if !yes => self.save_image_edit(ctx, ed),
                _ => {}
            },
            Confirm::CropSketch => {
                if let Some(ed) = self.image_editor.take() {
                    self.save_image_edit(ctx, ed);
                }
            }
            Confirm::QuitUnsaved => {
                if !yes {
                    self.save_now();
                }
                if yes || !self.dirty {
                    // (nothing left to save: the window may close)
                    self.dirty = false;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                } else {
                    self.confirm = Some(Confirm::QuitUnsaved);
                }
            }
            Confirm::StartOver => match Library::set_unreadable_aside() {
                Ok(p) => {
                    self.retry_load(ctx);
                    self.notify(ctx, trf("L'ancien fichier est gardé sous le nom {0}", &[("0", &p.display())]));
                }
                Err(e) => {
                    self.notify(ctx, trf("Le fichier n'a pas pu être renommé : {e}", &[("e", &e)]));
                }
            },
        }
    }

    /// What the user must know whatever is on screen.
    pub(super) fn banners(&mut self, ui: &mut egui::Ui) {
        let t = self.theme();
        let frame = || {
            egui::Frame::new()
                .fill(t.list_bg.blend(t.highlight_bg.gamma_multiply(0.6)))
                .inner_margin(Margin::symmetric(16, 6))
        };
        if self.other_instance {
            egui::Panel::top("readonly-banner").frame(frame()).show(ui, |ui| {
                ui.label(egui::RichText::new(tr("Grassfield Notes est déjà ouvert dans une autre fenêtre : celle-ci affiche vos notes sans les modifier.")).color(t.text).size(12.5));
            });
        }
        if let Some(e) = self.save_error.clone() {
            egui::Panel::top("save-banner").frame(frame()).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        egui::RichText::new(trf(
                            "Vos derniers changements ne sont pas enregistrés ({e}). Nouvel essai toutes les 5 secondes.",
                            &[("e", &e)],
                        ))
                        .color(t.text)
                        .size(12.5),
                    );
                    if ui.button(tr("Réessayer maintenant")).clicked() {
                        self.save_now();
                    }
                });
            });
        }
    }

    /// Shown instead of the notes when the library file cannot be read.
    pub(super) fn unreadable_screen(&mut self, ui: &mut egui::Ui) {
        let t = self.theme();
        let ctx = ui.ctx().clone();
        let error = self.unreadable.clone().unwrap_or_default();
        ui.add_space(ui.available_height() * 0.2);
        ui.vertical_centered(|ui| {
            ui.set_max_width(620.0);
            ui.label(
                egui::RichText::new(tr("Vos notes n'ont pas pu être lues"))
                    .font(FontId::new(22.0, FontFamily::Name("bold".into())))
                    .color(t.text),
            );
            ui.add_space(8.0);
            ui.label(
                egui::RichText::new(tr(
                    "Le fichier qui les contient est là, mais il ne s'ouvre pas. Rien n'a été modifié ni effacé.",
                ))
                .color(t.muted),
            );
            ui.add_space(10.0);
            egui::Frame::new().fill(t.code_bg).corner_radius(6.0).inner_margin(Margin::symmetric(12, 10)).show(
                ui,
                |ui| {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(format!("{}\n{error}", Library::data_path().display()))
                                .monospace()
                                .size(12.5)
                                .color(t.text),
                        )
                        .wrap(),
                    );
                },
            );
            ui.add_space(14.0);
            if ui.button(tr("Réessayer")).clicked() {
                self.retry_load(&ctx);
            }
            ui.add_space(4.0);
            if ui.button(tr("Ouvrir le dossier")).clicked() {
                let _ = crate::platform::open_path(&Library::data_dir());
            }
            ui.add_space(4.0);
            if self.lock.is_some() && ui.button(tr("Commencer un nouveau carnet")).clicked() {
                self.actions.push(Action::Ask(Confirm::StartOver));
            }
        });
    }

    /// Remember the width of a column once the mouse lets go of its edge.
    pub(super) fn keep_width(
        &mut self,
        ctx: &egui::Context,
        width: f32,
        field: impl Fn(&mut model::Settings) -> &mut f32,
    ) {
        let kept = field(&mut self.lib.settings);
        if (*kept - width).abs() > 1.0 && !ctx.input(|i| i.pointer.any_down()) {
            *kept = width;
            self.mark_dirty(ctx);
        }
    }
}
