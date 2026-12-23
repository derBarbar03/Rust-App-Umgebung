//! Protokoll der Umgebung: was beim Starten, Einbetten und Beenden passiert.
//! Liegt als `protokoll.txt` neben den Einstellungen und beginnt mit jedem Start neu.

use std::io::Write;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

struct Protokoll {
    datei: std::fs::File,
    start: Instant,
}

static PROTOKOLL: OnceLock<Mutex<Protokoll>> = OnceLock::new();

pub fn starten(dir: &Path) {
    let _ = std::fs::create_dir_all(dir);
    if let Ok(datei) = std::fs::File::create(dir.join("protokoll.txt")) {
        let _ = PROTOKOLL.set(Mutex::new(Protokoll { datei, start: Instant::now() }));
    }
}

/// Schreibt eine Zeile sofort auf die Platte, damit sie auch bei einem Hänger da ist.
pub fn schreiben(text: impl AsRef<str>) {
    if let Some(p) = PROTOKOLL.get() {
        if let Ok(mut p) = p.lock() {
            let t = p.start.elapsed().as_secs_f32();
            let _ = writeln!(p.datei, "{t:8.3}  {}", text.as_ref());
            let _ = p.datei.flush();
        }
    }
}

macro_rules! protokoll {
    ($($arg:tt)*) => { $crate::protokoll::schreiben(format!($($arg)*)) };
}
pub(crate) use protokoll;
