//! The system's own Open and Save panels, through the XDG desktop portal (FileChooser).
//! In Grassfield these are Grassfield's panels; elsewhere, those of the desktop in use.
//!
//! A panel runs on a background thread and the window polls its answer. When no portal
//! answers, the caller falls back to the built-in chooser (or the default export folder).

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};

#[cfg_attr(not(target_os = "linux"), allow(dead_code))] // the portal answers only on Linux
pub enum Answer {
    Files(Vec<PathBuf>),
    Cancelled,
    /// no portal (or no FileChooser) on this system
    Unavailable,
}

/// What to ask for.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))] // read only by the Linux portal
pub enum Ask {
    /// pick existing files, filtered by extension
    Open { multiple: bool, filter: (String, Vec<&'static str>) },
    /// pick a folder
    Folder,
    /// pick where to save, with a suggested name
    Save { name: String },
}

/// How long the portal has to show up and say it has a FileChooser.
#[cfg(target_os = "linux")]
const START_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(8);
/// A panel that never answers is given up after this (the built-in chooser takes over).
#[cfg(target_os = "linux")]
const ANSWER_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15 * 60);

static UNAVAILABLE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Worth trying: a Linux desktop session, and no portal failure seen so far.
pub fn available() -> bool {
    cfg!(target_os = "linux")
        && !UNAVAILABLE.load(std::sync::atomic::Ordering::Relaxed)
        && std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some()
}

/// Show a panel; the answer arrives on the returned channel.
pub fn ask(ctx: &eframe::egui::Context, title: String, ask: Ask, folder: Option<PathBuf>) -> Receiver<Answer> {
    let (tx, rx) = channel();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let answer = run(&title, ask, folder.as_deref());
        if matches!(answer, Answer::Unavailable) {
            UNAVAILABLE.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        let _ = tx.send(answer);
        ctx.request_repaint();
    });
    rx
}

/// What became of a print.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub enum Printed {
    Sent,
    /// the panel's Cancel button
    Cancelled,
    /// the panel ended in some other way, or is still waiting after a long time
    NotSent,
    /// no Print panel on this system: the PDF, to be opened instead
    NoPanel(PathBuf),
    Failed(String),
}

/// Show the system's Print panel for the PDF that `make` writes, on a thread of its own.
pub fn print(
    ctx: &eframe::egui::Context,
    title: String,
    make: impl FnOnce() -> std::io::Result<PathBuf> + Send + 'static,
) -> Receiver<Printed> {
    let (tx, rx) = channel();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let answer = match make() {
            Err(e) => Printed::Failed(e.to_string()),
            Ok(pdf) => match print_file(&title, &pdf) {
                Some(answer) => {
                    crate::export::forget_print_copy();
                    answer
                }
                None => Printed::NoPanel(pdf),
            },
        };
        let _ = tx.send(answer);
        ctx.request_repaint();
    });
    rx
}

#[cfg(target_os = "linux")]
fn print_file(title: &str, pdf: &Path) -> Option<Printed> {
    use ashpd::desktop::print::{PrintOptions, PrintProxy};
    use ashpd::desktop::ResponseError;
    std::env::var_os("DBUS_SESSION_BUS_ADDRESS")?;
    let file = std::fs::File::open(pdf).ok()?;
    async_io::block_on(async {
        // (a portal without a Print panel says so here, or never answers)
        let proxy = within(START_TIMEOUT, async {
            portal_version("org.freedesktop.portal.Print").await.ok()?;
            PrintProxy::new().await.ok()
        })
        .await?;
        let asked = async {
            let request = proxy.print(None, title, &file, PrintOptions::default().set_modal(true)).await?;
            request.response()
        };
        match within(ANSWER_TIMEOUT, async { Some(asked.await) }).await {
            Some(Ok(())) => Some(Printed::Sent),
            // (the PDF is opened only where there is no panel: never after one, nor over one
            // that is still waiting)
            Some(Err(ashpd::Error::Response(ResponseError::Cancelled))) => Some(Printed::Cancelled),
            Some(Err(e)) => was_asked(&e).then_some(Printed::NotSent),
            None => Some(Printed::NotSent),
        }
    })
}

/// The request was accepted and ended without a choice: "cancelled" for the panel's Cancel
/// button, "ended in some other way" for GTK's panels closed with Escape or with the window's
/// own button. Any other error means that no panel was asked for.
#[cfg(target_os = "linux")]
fn was_asked(e: &ashpd::Error) -> bool {
    matches!(e, ashpd::Error::Response(_))
}

#[cfg(not(target_os = "linux"))]
fn print_file(_: &str, _: &Path) -> Option<Printed> {
    None
}

#[cfg(target_os = "linux")]
fn run(title: &str, ask: Ask, folder: Option<&Path>) -> Answer {
    use ashpd::desktop::file_chooser::{FileFilter, SelectedFiles};
    let folder = folder.filter(|f| f.is_dir());
    let show = async {
        let request = match ask {
            Ask::Open { multiple, filter } => {
                let mut f = FileFilter::new(&filter.0);
                for ext in &filter.1 {
                    f = f.glob(&any_case_glob(ext));
                }
                SelectedFiles::open_file()
                    .title(title)
                    .modal(true)
                    .multiple(multiple)
                    .filter(f)
                    .current_folder::<&Path>(folder)?
                    .send()
                    .await?
            }
            Ask::Folder => {
                SelectedFiles::open_file()
                    .title(title)
                    .modal(true)
                    .directory(true)
                    .current_folder::<&Path>(folder)?
                    .send()
                    .await?
            }
            Ask::Save { name } => {
                SelectedFiles::save_file()
                    .title(title)
                    .modal(true)
                    .current_name(name.as_str())
                    .current_folder::<&Path>(folder)?
                    .send()
                    .await?
            }
        };
        request.response()
    };
    let result = async_io::block_on(async {
        // a portal that does not even say it has a FileChooser within a few seconds is
        // not there; one that never answers the panel is given up much later
        within(START_TIMEOUT, async { portal_version("org.freedesktop.portal.FileChooser").await.ok() }).await?;
        within(ANSWER_TIMEOUT, async { Some(show.await) }).await
    });
    match result {
        Some(Ok(files)) => Answer::Files(files.uris().iter().filter_map(|u| file_uri_to_path(u.as_str())).collect()),
        Some(Err(e)) if was_asked(&e) => Answer::Cancelled,
        Some(Err(_)) | None => Answer::Unavailable,
    }
}

/// "*.[jJ][pP][gG]": portals compare names letter for letter, and cameras write "IMG_1.JPG".
#[cfg(target_os = "linux")]
fn any_case_glob(ext: &str) -> String {
    let mut out = String::from("*.");
    for c in ext.chars() {
        if c.is_ascii_alphabetic() {
            out.extend(['[', c.to_ascii_lowercase(), c.to_ascii_uppercase(), ']']);
        } else {
            out.push(c);
        }
    }
    out
}

/// `fut`'s answer, or None when it takes longer than `limit`.
#[cfg(target_os = "linux")]
async fn within<T>(limit: std::time::Duration, fut: impl std::future::Future<Output = Option<T>>) -> Option<T> {
    futures_lite::future::or(fut, async {
        async_io::Timer::after(limit).await;
        None
    })
    .await
}

/// The version of a portal's `interface`, which only a running portal with a backend for it
/// can give.
#[cfg(target_os = "linux")]
async fn portal_version(interface: &'static str) -> ashpd::zbus::Result<u32> {
    let conn = ashpd::zbus::Connection::session().await?;
    let proxy =
        ashpd::zbus::Proxy::new(&conn, "org.freedesktop.portal.Desktop", "/org/freedesktop/portal/desktop", interface)
            .await?;
    proxy.get_property::<u32>("version").await
}

#[cfg(not(target_os = "linux"))]
fn run(_: &str, _: Ask, _: Option<&Path>) -> Answer {
    Answer::Unavailable
}

/// A local path from a `file://` URI (percent-decoded). Other URIs are refused.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))] // portal answers are Linux only
pub fn file_uri_to_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    // "file:///path" (empty host) or "file://localhost/path"
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    if !rest.starts_with('/') {
        return None;
    }
    let bytes = rest.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = bytes.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok())?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        Some(PathBuf::from(std::ffi::OsString::from_vec(out)))
    }
    #[cfg(not(unix))]
    String::from_utf8(out).ok().map(PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn a_panel_closed_with_escape_is_a_closed_panel() {
        use ashpd::desktop::ResponseError;
        assert!(was_asked(&ashpd::Error::Response(ResponseError::Cancelled)));
        assert!(was_asked(&ashpd::Error::Response(ResponseError::Other)));
        // no portal, or one that refuses the request: no panel was asked for
        assert!(!was_asked(&ashpd::Error::NoResponse));
        assert!(!was_asked(&ashpd::Error::Zbus(ashpd::zbus::Error::InterfaceNotFound)));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_portal_that_never_answers_is_given_up() {
        let t = std::time::Instant::now();
        let never =
            async_io::block_on(within(std::time::Duration::from_millis(200), std::future::pending::<Option<u8>>()));
        assert_eq!(never, None);
        assert!(t.elapsed() < std::time::Duration::from_secs(5));
        let quick = async_io::block_on(within(std::time::Duration::from_secs(5), async { Some(7) }));
        assert_eq!(quick, Some(7));
    }

    #[test]
    fn file_uris_become_paths() {
        assert_eq!(file_uri_to_path("file:///home/a/Mes%20notes.md"), Some(PathBuf::from("/home/a/Mes notes.md")));
        assert_eq!(file_uri_to_path("file://localhost/tmp/x"), Some(PathBuf::from("/tmp/x")));
        assert_eq!(file_uri_to_path("file:///caf%C3%A9.md"), Some(PathBuf::from("/café.md")));
        assert_eq!(file_uri_to_path("https://example.org/x"), None);
        assert_eq!(file_uri_to_path("file://server/share/x"), None);
        assert_eq!(file_uri_to_path("file:///bad%2"), None);
    }
}
