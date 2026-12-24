#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! App-Umgebung: öffnet die Rust-Apps aus dem App-Ordner als Tabs in einem Fenster.

#[path = "../../sdk/umgebung.rs"]
mod umgebung;

mod einstellungen;
mod fenster;
mod infobereich;
mod katalog;
mod oberflaeche;
mod protokoll;
mod prozess;
mod updates;

use protokoll::protokoll;

use eframe::egui;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, OnceLock};

/// Nach einem Update der Umgebung: beim Beenden die neue Version starten
pub static NEUSTART: AtomicBool = AtomicBool::new(false);

static EIGENE_EXE: OnceLock<PathBuf> = OnceLock::new();

/// Pfad der Umgebung, gemerkt beim Start. Er gilt auch, nachdem ein Update die laufende Datei umbenannt hat.
pub fn eigene_exe() -> &'static Path {
    EIGENE_EXE.get_or_init(|| std::env::current_exe().unwrap_or_else(|_| PathBuf::from("app-umgebung.exe")))
}

/// Kommandozeile beim Start mit Windows
pub const AUTOSTART_ARG: &str = "--autostart";

fn main() -> eframe::Result {
    let exe = eigene_exe().to_path_buf();
    let konfig = einstellungen::konfig_ordner();
    // Nur eine Umgebung: Ein zweiter Start holt die laufende nach vorn und endet.
    // Nach einem Update wartet die neue Version, bis die alte beendet ist.
    let nach_update = std::env::var_os("APP_UMGEBUNG_NACH_UPDATE").is_some();
    if fenster::instanz_pruefen(&fenster::sperr_name(&konfig), nach_update) == fenster::Instanz::Zweite {
        let host = std::fs::read_to_string(konfig.join("fenster.txt")).ok().and_then(|t| t.trim().parse().ok());
        if let Some(h) = host {
            fenster::andere_zeigen(h, oberflaeche::ZEIGEN);
        }
        return Ok(());
    }
    protokoll::starten(&konfig);
    protokoll!("App-Umgebung {} startet", env!("CARGO_PKG_VERSION"));
    fenster::host_vorbereiten();
    // Befehle aus den Apps, etwa Strg+Tab, kommen als Fensternachricht an
    let (tx, rx) = channel::<usize>();
    let kontext: Arc<OnceLock<egui::Context>> = Arc::new(OnceLock::new());
    // Beim Start mit Windows: im Infobereich verstecken, wenn er an ist, sonst minimiert
    let einst = einstellungen::Einstellungen::laden(&konfig);
    let autostart = std::env::args().any(|a| a == AUTOSTART_ARG);
    let versteckt = autostart && einst.infobereich && cfg!(windows);
    #[allow(unused_mut)]
    let mut options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("App-Umgebung")
            .with_app_id("app-umgebung")
            .with_inner_size([1400.0, 880.0])
            .with_min_inner_size([960.0, 600.0])
            .with_visible(!versteckt)
            .with_icon(oberflaeche::programmsymbol()),
        // OpenGL achtet auf die Kindfenster der Apps und malt nicht darüber
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    #[cfg(windows)]
    {
        let k = kontext.clone();
        options.event_loop_builder = Some(Box::new(move |builder| {
            use winit::platform::windows::EventLoopBuilderExtWindows;
            let nachricht = fenster::befehl_nachricht();
            builder.with_msg_hook(move |msg| {
                let msg = unsafe { &*(msg as *const windows_sys::Win32::UI::WindowsAndMessaging::MSG) };
                // Systemweites Tastenkürzel Strg+Alt+Leertaste
                if msg.message == windows_sys::Win32::UI::WindowsAndMessaging::WM_HOTKEY && msg.wParam == fenster::KUERZEL_ID {
                    let _ = tx.send(oberflaeche::UMSCHALTEN);
                    if let Some(ctx) = k.get() {
                        ctx.request_repaint();
                    }
                    return true;
                }
                if nachricht != 0 && msg.message == nachricht {
                    let _ = tx.send(msg.wParam);
                    if let Some(ctx) = k.get() {
                        ctx.request_repaint();
                    }
                    return true;
                }
                false
            });
        }));
    }
    #[cfg(not(windows))]
    drop(tx);
    let ergebnis = eframe::run_native(
        "App-Umgebung",
        options,
        Box::new(move |cc| {
            protokoll!("Fenster und OpenGL bereit");
            let _ = kontext.set(cc.egui_ctx.clone());
            if autostart && !versteckt {
                cc.egui_ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
            }
            Ok(Box::new(oberflaeche::Umgebung::neu(cc, rx, versteckt)))
        }),
    );
    if let Err(e) = &ergebnis {
        protokoll!("Fehler: {e}");
    }
    if NEUSTART.load(Ordering::SeqCst) {
        // Die neue Version liegt jetzt unter dem alten Namen. Sie prüft sich nicht gleich noch einmal.
        // Mit denselben Argumenten, damit ein Start mit Windows versteckt bleibt
        match std::process::Command::new(&exe).args(std::env::args().skip(1)).env("APP_UMGEBUNG_NACH_UPDATE", "1").spawn() {
            Ok(_) => protokoll!("Neue Version gestartet"),
            Err(e) => protokoll!("Neue Version startet nicht: {e}"),
        }
    }
    protokoll!("App-Umgebung beendet");
    ergebnis
}
