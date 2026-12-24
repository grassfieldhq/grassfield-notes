//! What the desktop says about its look, through the XDG Settings portal: light or
//! dark, the accent colour, more contrast, less motion. Asked once at start, then told
//! of each change. In a Grassfield session, also where the window's buttons go.

use std::sync::{Mutex, OnceLock};

/// The desktop's look. `None`: it does not say.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Look {
    pub dark: Option<bool>,
    /// red, green, blue, 0 to 1
    pub accent: Option<[f32; 3]>,
    pub contrast: bool,
    pub still: bool,
    /// the window's buttons are on the right (Grassfield: Settings › Desktop and Dock)
    pub controls_right: bool,
}

fn store() -> &'static Mutex<Look> {
    static LOOK: OnceLock<Mutex<Look>> = OnceLock::new();
    LOOK.get_or_init(Default::default)
}

pub fn look() -> Look {
    *store().lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn set(ctx: &eframe::egui::Context, look: Look) {
    let mut now = store().lock().unwrap_or_else(|e| e.into_inner());
    if *now != look {
        *now = look;
        drop(now);
        ctx.request_repaint();
    }
}

/// This is a Grassfield session: the window draws its own bar, as the system's apps do.
pub fn grassfield() -> bool {
    static IS: OnceLock<bool> = OnceLock::new();
    *IS.get_or_init(|| cfg!(target_os = "linux") && std::env::var_os("GRASSFIELD_SESSION").is_some_and(|v| v == "1"))
}

/// Tell the compositor that this window draws its own bar, so it adds none (the tag of
/// Grassfield's own apps). The session has a rule for the app; this is for one that does not
/// know it yet.
pub fn claim_titlebar() {
    if !grassfield() || std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_none() {
        return;
    }
    const TAG: &str = "grassfield-client-chrome";
    let hyprctl = |args: &[&str]| {
        let out = std::process::Command::new("hyprctl").args(args).output().ok()?;
        Some(String::from_utf8_lossy(&out.stdout).into_owned())
    };
    let _ = std::thread::Builder::new().name("titlebar".into()).spawn(move || {
        // (the window appears a moment after this starts)
        for _ in 0..20 {
            std::thread::sleep(std::time::Duration::from_millis(150));
            let Some(clients) = hyprctl(&["clients", "-j"]) else { return };
            let Some((address, tagged)) = own_window(&clients, std::process::id(), TAG) else { continue };
            if !tagged {
                let ask = format!("hl.dsp.window.tag({{ tag = '+{TAG}', window = 'address:{address}' }})");
                let _ = hyprctl(&["dispatch", &ask]);
            }
            return;
        }
    });
}

/// The address of this process's window in Hyprland's list, and whether it has the tag.
fn own_window(clients: &str, pid: u32, tag: &str) -> Option<(String, bool)> {
    let list = serde_json::from_str::<serde_json::Value>(clients).ok()?;
    let mine = list.as_array()?.iter().find(|w| w["pid"].as_u64() == Some(pid as u64))?;
    let address = mine["address"].as_str()?;
    // (it goes into a command: an address and nothing else)
    let hex = address.strip_prefix("0x")?;
    if hex.is_empty() || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    // (Hyprland writes "*" after a tag a rule gave)
    let tagged = mine["tags"]
        .as_array()
        .is_some_and(|t| t.iter().any(|x| x.as_str().is_some_and(|x| x.trim_end_matches('*') == tag)));
    Some((address.to_string(), tagged))
}

#[cfg(not(target_os = "linux"))]
pub fn follow(_: &eframe::egui::Context) {}

/// Read the look now, then follow it, on a thread that sleeps between two changes.
#[cfg(target_os = "linux")]
pub fn follow(ctx: &eframe::egui::Context) {
    if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_none() {
        return;
    }
    let ctx = ctx.clone();
    let _ = std::thread::Builder::new().name("system-look".into()).spawn(move || {
        async_io::block_on(async {
            use ashpd::desktop::settings::{ColorScheme, Contrast, ReducedMotion, Settings};
            use futures_lite::StreamExt;
            let Ok(settings) = Settings::new().await else { return };
            // (subscribed before the first reading: no change is missed in between)
            let Ok(changes) = settings.receive_setting_changed().await else { return };
            let mut changes = std::pin::pin!(changes);
            loop {
                let accent =
                    settings.accent_color().await.ok().map(|c| [c.red(), c.green(), c.blue()].map(|v| v as f32));
                set(
                    &ctx,
                    Look {
                        dark: match settings.color_scheme().await {
                            Ok(ColorScheme::PreferDark) => Some(true),
                            Ok(ColorScheme::PreferLight) => Some(false),
                            _ => None,
                        },
                        // (a colour out of range: the desktop has no accent)
                        accent: accent.filter(|c| c.iter().all(|v| (0.0..=1.0).contains(v))),
                        contrast: matches!(settings.contrast().await, Ok(Contrast::High)),
                        still: matches!(settings.reduced_motion().await, Ok(ReducedMotion::ReducedMotion)),
                        controls_right: grassfield() && controls_right(),
                    },
                );
                if changes.next().await.is_none() {
                    return;
                }
            }
        });
    });
}

/// `windows.controlsSide` of Grassfield's settings (the portal has no word for it).
#[cfg(target_os = "linux")]
fn controls_right() -> bool {
    let Some(file) = dirs::config_dir().map(|d| d.join("grassfield").join("grassfield.json")) else { return false };
    // (a settings file is small; anything else there is not one)
    if !std::fs::metadata(&file).is_ok_and(|m| m.is_file() && m.len() < 1 << 20) {
        return false;
    }
    let text = std::fs::read_to_string(file).unwrap_or_default();
    side_is_right(&text)
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn side_is_right(text: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(text)
        .ok()
        .and_then(|v| v.pointer("/windows/controlsSide").and_then(|s| s.as_str().map(|s| s == "right")))
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_side_of_the_buttons_is_read_from_grassfield_settings() {
        assert!(super::side_is_right(r#"{"windows": {"controlsSide": "right"}}"#));
        assert!(!super::side_is_right(r#"{"windows": {"controlsSide": "left"}}"#));
        assert!(!super::side_is_right(r#"{"windows": {}}"#));
        assert!(!super::side_is_right("not json"));
    }

    #[test]
    fn the_window_is_found_among_the_others() {
        let list = r#"[{"address": "0x1f", "pid": 7, "tags": []},
            {"address": "0x2a", "pid": 42, "tags": ["grassfield-client-chrome*"]}, {"address": "0x3; rm", "pid": 9}]"#;
        let find = |pid| super::own_window(list, pid, "grassfield-client-chrome");
        assert_eq!(find(7), Some(("0x1f".into(), false)));
        assert_eq!(find(42), Some(("0x2a".into(), true)));
        assert_eq!((find(9), find(1)), (None, None));
    }
}
