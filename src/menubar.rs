//! The app's menus in the desktop's own menu bar (Grassfield's, KDE's), over D-Bus: they
//! are announced to `com.canonical.AppMenu.Registrar` when one runs and described as
//! `com.canonical.dbusmenu`. Everything in them is also in the window, so a desktop
//! without such a bar loses nothing.
//!
//! The menu bar is told again only when something it shows changed (another note, a tick,
//! the language).

use crate::i18n::tr;
use std::sync::{Mutex, OnceLock};

/// What the lines depend on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Look {
    /// a note is shown and can be changed
    pub note: bool,
    pub pinned: bool,
    pub archived: bool,
    /// a Markdown file opened on its own is shown
    pub file: bool,
    pub focus_mode: bool,
    pub info: bool,
    pub previews: bool,
    pub language: usize,
}

/// What a line does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    NewNote,
    OpenFile,
    Import,
    Scan,
    Export,
    Print,
    SaveFile,
    CloseFile,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
    Find,
    /// a formatting button, by its place in the toolbar
    Format(usize),
    Pin,
    Sketch,
    Attach,
    Duplicate,
    Archive,
    Trash,
    FocusMode,
    Info,
    Previews,
    Settings,
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))] // written on D-Bus, which only Linux has
struct Line {
    label: &'static str,
    /// its keys, as D-Bus menus name them: "Control+Shift+E" ("" for none)
    keys: &'static str,
    /// none: a separator
    command: Option<Command>,
    enabled: bool,
    ticked: Option<bool>,
}

fn line(label: &'static str, keys: &'static str, command: Command) -> Line {
    Line { label, keys, command: Some(command), enabled: true, ticked: None }
}

impl Line {
    fn when(self, enabled: bool) -> Line {
        Line { enabled, ..self }
    }
    fn tick(self, on: bool) -> Line {
        Line { ticked: Some(on), ..self }
    }
}

fn separator() -> Line {
    Line { label: "", keys: "", command: None, enabled: true, ticked: None }
}

fn menus(l: &Look) -> Vec<(&'static str, Vec<Line>)> {
    use Command as C;
    let library = !l.file;
    vec![
        (
            tr("Fichier"),
            vec![
                line(tr("Nouvelle note"), "Control+N", C::NewNote),
                line(tr("Ouvrir un fichier Markdown…"), "Control+O", C::OpenFile),
                separator(),
                line(tr("Importer des notes (.md, .txt)…"), "", C::Import).when(library),
                line(tr("Numériser un document…"), "", C::Scan).when(library),
                line(tr("Exporter en Markdown…"), "Control+Shift+E", C::Export).when(l.note),
                line(tr("Imprimer…"), "Control+P", C::Print).when(l.note || l.file),
                separator(),
                line(tr("Enregistrer le fichier"), "Control+S", C::SaveFile).when(l.file),
                line(tr("Fermer le fichier"), "Control+W", C::CloseFile).when(l.file),
            ],
        ),
        (
            tr("Édition"),
            vec![
                line(tr("Annuler la modification"), "Control+Z", C::Undo),
                line(tr("Rétablir"), "Control+Shift+Z", C::Redo),
                separator(),
                line(tr("Couper"), "Control+X", C::Cut),
                line(tr("Copier"), "Control+C", C::Copy),
                line(tr("Coller"), "Control+V", C::Paste),
                line(tr("Tout sélectionner"), "Control+A", C::SelectAll),
                separator(),
                line(tr("Rechercher dans les notes"), "Control+F", C::Find).when(library),
            ],
        ),
        (
            tr("Format"),
            vec![
                line(tr("Titre 1"), "", C::Format(0)).when(l.note),
                line(tr("Titre 2"), "", C::Format(1)).when(l.note),
                line(tr("Titre 3"), "", C::Format(2)).when(l.note),
                separator(),
                line(tr("Gras"), "Control+B", C::Format(3)).when(l.note),
                line(tr("Italique"), "Control+I", C::Format(4)).when(l.note),
                line(tr("Barré"), "Control+Shift+X", C::Format(5)).when(l.note),
                line(tr("Surligner"), "Control+Shift+H", C::Format(6)).when(l.note),
                line(tr("Code en ligne"), "", C::Format(7)).when(l.note),
                separator(),
                line(tr("Liste à puces"), "", C::Format(8)).when(l.note),
                line(tr("Liste de tâches"), "", C::Format(9)).when(l.note),
                line(tr("Citation"), "", C::Format(10)).when(l.note),
                line(tr("Lien vers une note"), "Control+K", C::Format(11)).when(l.note),
                line(tr("Insérer un tableau"), "", C::Format(14)).when(l.note),
            ],
        ),
        (
            tr("Note"),
            vec![
                line(tr("Épingler"), "Control+Shift+P", C::Pin).when(l.note).tick(l.pinned),
                line(tr("Dupliquer"), "", C::Duplicate).when(l.note),
                separator(),
                line(tr("Joindre un document…"), "", C::Attach).when(l.note),
                line(tr("Nouveau croquis dans la note"), "", C::Sketch).when(l.note),
                separator(),
                line(tr("Archiver"), "", C::Archive).when(l.note).tick(l.archived),
                line(tr("Mettre à la corbeille"), "Control+Delete", C::Trash).when(l.note),
            ],
        ),
        (
            tr("Présentation"),
            vec![
                line(tr("Mode concentration"), "Control+Shift+F", C::FocusMode).when(library).tick(l.focus_mode),
                line(tr("Infos"), "Control+Shift+I", C::Info).when(library).tick(l.info),
                line(tr("Afficher les aperçus"), "", C::Previews).when(library).tick(l.previews),
                separator(),
                line(tr("Réglages"), "Control+comma", C::Settings),
            ],
        ),
    ]
}

#[derive(Default)]
struct State {
    look: Look,
    revision: u32,
    /// lines chosen, not done yet
    chosen: Vec<Command>,
    /// tells the menu bar of a new revision (none: no menu bar)
    told: Option<std::sync::mpsc::Sender<u32>>,
}

fn state() -> std::sync::MutexGuard<'static, State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// What the window shows now.
pub fn show(look: Look) {
    let mut s = state();
    if s.look != look {
        s.look = look;
        s.revision = s.revision.wrapping_add(1);
        let revision = s.revision;
        if let Some(told) = &s.told {
            let _ = told.send(revision);
        }
    }
}

/// The lines chosen since the last frame.
pub fn chosen() -> Vec<Command> {
    std::mem::take(&mut state().chosen)
}

/// The number of a menu and of a line in it, the same whatever is greyed or ticked; 0 is the bar.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn menu_id(menu: usize) -> i32 {
    100 * (menu as i32 + 1)
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn line_id(menu: usize, place: usize) -> i32 {
    menu_id(menu) + 1 + place as i32
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn command_of(l: &Look, id: i32) -> Option<Command> {
    let menu = usize::try_from(id / 100 - 1).ok()?;
    let place = usize::try_from(id % 100 - 1).ok()?;
    menus(l).get(menu)?.1.get(place).filter(|x| x.enabled)?.command
}

#[cfg(not(target_os = "linux"))]
pub fn start(_: &eframe::egui::Context) {}

#[cfg(target_os = "linux")]
pub use bus::start;

#[cfg(target_os = "linux")]
mod bus {
    use super::*;
    use std::collections::HashMap;
    use zbus::fdo;
    use zbus::zvariant::{ObjectPath, OwnedValue, Value};

    const REGISTRAR: &str = "com.canonical.AppMenu.Registrar";
    const PATH: &str = "/org/grassfield/Notes/MenuBar";

    type Properties = HashMap<String, OwnedValue>;
    /// `(ia{sv}av)`: an entry, what it shows, what is under it
    type Node = (i32, Properties, Vec<OwnedValue>);

    struct Menu {
        ctx: eframe::egui::Context,
    }

    fn unknown(id: i32) -> fdo::Error {
        fdo::Error::InvalidArgs(format!("no entry {id}"))
    }

    pub(super) fn properties(l: &Look, id: i32, wanted: &[String]) -> Option<Properties> {
        let mut out = Properties::new();
        let mut put = |name: &str, value: Value<'_>| {
            if wanted.is_empty() || wanted.iter().any(|w| w == name) {
                if let Ok(v) = value.try_to_owned() {
                    out.insert(name.to_string(), v);
                }
            }
        };
        if id == 0 {
            put("children-display", Value::from("submenu"));
            return Some(out);
        }
        let all = menus(l);
        let (label, lines) = all.get(usize::try_from(id / 100 - 1).ok()?)?;
        if id % 100 == 0 {
            put("label", Value::from(*label));
            put("children-display", Value::from("submenu"));
            return Some(out);
        }
        let x = lines.get(usize::try_from(id % 100 - 1).ok()?)?;
        if x.command.is_none() {
            put("type", Value::from("separator"));
            return Some(out);
        }
        // (a lone "_" would mark a key to press)
        put("label", Value::from(x.label.replace('_', "__")));
        if !x.enabled {
            put("enabled", Value::from(false));
        }
        if !x.keys.is_empty() {
            put("shortcut", Value::from(vec![x.keys.split('+').collect::<Vec<_>>()]));
        }
        if let Some(on) = x.ticked {
            put("toggle-type", Value::from("checkmark"));
            put("toggle-state", Value::from(i32::from(on)));
        }
        Some(out)
    }

    pub(super) fn node(l: &Look, id: i32, depth: i32, wanted: &[String]) -> Option<Node> {
        let props = properties(l, id, wanted)?;
        let all = menus(l);
        let under: Vec<i32> = match id {
            _ if depth == 0 => Vec::new(),
            0 => (0..all.len()).map(menu_id).collect(),
            _ if id % 100 == 0 => {
                let menu = (id / 100 - 1) as usize;
                (0..all.get(menu)?.1.len()).map(|k| line_id(menu, k)).collect()
            }
            _ => Vec::new(),
        };
        let children = under
            .into_iter()
            .filter_map(|c| node(l, c, depth - 1, wanted))
            .filter_map(|n| Value::from(n).try_into().ok())
            .collect();
        Some((id, props, children))
    }

    #[zbus::interface(name = "com.canonical.dbusmenu")]
    impl Menu {
        fn get_layout(&self, parent: i32, depth: i32, names: Vec<String>) -> fdo::Result<(u32, Node)> {
            let (look, revision) = {
                let s = state();
                (s.look, s.revision)
            };
            Ok((revision, node(&look, parent, depth, &names).ok_or_else(|| unknown(parent))?))
        }

        fn get_group_properties(&self, ids: Vec<i32>, names: Vec<String>) -> Vec<(i32, Properties)> {
            let look = state().look;
            ids.into_iter().take(1000).filter_map(|id| Some((id, properties(&look, id, &names)?))).collect()
        }

        fn get_property(&self, id: i32, name: String) -> fdo::Result<OwnedValue> {
            let look = state().look;
            let mut all = properties(&look, id, &[]).ok_or_else(|| unknown(id))?;
            all.remove(&name).ok_or_else(|| unknown(id))
        }

        fn event(&self, id: i32, what: String, _data: Value<'_>, _time: u32) {
            if what != "clicked" {
                return;
            }
            let mut s = state();
            // (bounded: a program that sends events without end fills nothing)
            if let Some(command) = command_of(&s.look, id).filter(|_| s.chosen.len() < 32) {
                s.chosen.push(command);
                drop(s);
                self.ctx.request_repaint();
            }
        }

        fn event_group(&self, events: Vec<(i32, String, OwnedValue, u32)>) -> Vec<i32> {
            for (id, what, _, time) in events.into_iter().take(32) {
                self.event(id, what, Value::from(0), time);
            }
            Vec::new()
        }

        fn about_to_show(&self, _id: i32) -> bool {
            false
        }

        fn about_to_show_group(&self, _ids: Vec<i32>) -> (Vec<i32>, Vec<i32>) {
            Default::default()
        }

        #[zbus(property)]
        fn version(&self) -> u32 {
            3
        }

        #[zbus(property)]
        fn text_direction(&self) -> &str {
            "ltr"
        }

        #[zbus(property)]
        fn status(&self) -> &str {
            "normal"
        }

        #[zbus(property)]
        fn icon_theme_path(&self) -> Vec<String> {
            Vec::new()
        }
    }

    async fn register(conn: &zbus::Connection) {
        // (a window's number, for X11 desktops: Wayland has none, the menu bar knows the
        // window by its process)
        let Ok(path) = ObjectPath::try_from(PATH) else { return };
        let args = (std::process::id(), path);
        let _ = conn
            .call_method(Some(REGISTRAR), "/com/canonical/AppMenu/Registrar", Some(REGISTRAR), "RegisterWindow", &args)
            .await;
    }

    async fn serve(ctx: eframe::egui::Context) -> zbus::Result<()> {
        use futures_lite::StreamExt;
        let conn = zbus::Connection::session().await?;
        let bus = fdo::DBusProxy::new(&conn).await?;
        let mut owners = bus.receive_name_owner_changed_with_args(&[(0, REGISTRAR)]).await?;
        let mut here = bus.name_has_owner(REGISTRAR.try_into()?).await.unwrap_or(false);
        // nothing is published until a menu bar asks for menus
        while !here {
            let Some(change) = owners.next().await else { return Ok(()) };
            here = change.args().is_ok_and(|a| a.new_owner().is_some());
        }
        conn.object_server().at(PATH, Menu { ctx }).await?;
        let (tx, rx) = std::sync::mpsc::channel::<u32>();
        let out = conn.clone();
        std::thread::Builder::new().name("menu-changes".into()).spawn(move || {
            for revision in rx {
                let body = (revision, 0i32);
                let sent = out.emit_signal(None::<&str>, PATH, "com.canonical.dbusmenu", "LayoutUpdated", &body);
                let _ = async_io::block_on(sent);
            }
        })?;
        state().told = Some(tx);
        register(&conn).await;
        while let Some(change) = owners.next().await {
            if change.args().is_ok_and(|a| a.new_owner().is_some()) {
                register(&conn).await;
            }
        }
        Ok(())
    }

    /// Publish the menus while the desktop has a menu bar for them (a thread that sleeps).
    pub fn start(ctx: &eframe::egui::Context) {
        if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_none() {
            return;
        }
        let ctx = ctx.clone();
        let _ = std::thread::Builder::new().name("menu-bar".into()).spawn(move || async_io::block_on(serve(ctx)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note() -> Look {
        Look { note: true, pinned: true, ..Default::default() }
    }

    #[test]
    fn a_greyed_line_does_nothing() {
        let l = note();
        assert_eq!(command_of(&l, line_id(0, 0)), Some(Command::NewNote));
        assert_eq!(command_of(&l, line_id(0, 2)), None); // a separator
        assert_eq!(command_of(&l, line_id(0, 8)), None); // save: no file is open
        assert_eq!(command_of(&Look { file: true, ..l }, line_id(0, 8)), Some(Command::SaveFile));
        for id in [-1, 0, 99, 100, 9999, i32::MIN, i32::MAX] {
            assert_eq!(command_of(&l, id), None);
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_layout_is_whole_and_well_formed() {
        use zbus::zvariant::{Type, Value};
        let l = note();
        let (id, _, children) = bus::node(&l, 0, -1, &[]).unwrap();
        assert_eq!((id, children.len()), (0, menus(&l).len()));
        for (k, child) in children.iter().enumerate() {
            let Value::Structure(s) = &**child else { panic!("{child:?}") };
            assert_eq!(s.signature().to_string(), "(ia{sv}av)");
            assert_eq!(s.fields()[0], Value::from(menu_id(k)));
        }
        assert_eq!(
            <(
                u32,
                (i32, std::collections::HashMap<String, zbus::zvariant::OwnedValue>, Vec<zbus::zvariant::OwnedValue>)
            )>::SIGNATURE
                .to_string(),
            "(u(ia{sv}av))"
        );
        // one level only
        assert!(bus::node(&l, 100, 0, &[]).unwrap().2.is_empty());
        assert!(bus::node(&l, 4242, -1, &[]).is_none());
        // the pinned note is ticked, and only what is asked for comes back
        let pin = bus::properties(&l, line_id(3, 0), &[]).unwrap();
        assert_eq!(pin["toggle-state"], Value::from(1i32).try_into().unwrap());
        assert_eq!(bus::properties(&l, line_id(3, 0), &["label".into()]).unwrap().len(), 1);
    }
}
