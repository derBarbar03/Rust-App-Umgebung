//! Protokoll der Umgebung: was beim Starten, Einbetten und Beenden passiert.
//! Liegt als `protokoll.txt` neben den Einstellungen und beginnt mit jedem Start neu.

use std::io::{Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

struct Protokoll {
    datei: std::fs::File,
    start: Instant,
    /// Seit dem Start geschriebene Byte, für die Obergrenze
    geschrieben: u64,
}

/// Läuft die Umgebung wochenlang im Infobereich, beginnt das Protokoll ab dieser Größe von vorn
const GRENZE: u64 = 2 * 1024 * 1024;

static PROTOKOLL: OnceLock<Mutex<Protokoll>> = OnceLock::new();

/// Beginnt das Protokoll neu. Nach einem Neustart durch ein Update wird angehängt,
/// damit der Verlauf des Updates erhalten bleibt.
pub fn starten(dir: &Path) {
    let _ = std::fs::create_dir_all(dir);
    let pfad = dir.join("protokoll.txt");
    let nach_update = std::env::var_os("APP_UMGEBUNG_NACH_UPDATE").is_some();
    let datei = if nach_update {
        std::fs::OpenOptions::new().create(true).append(true).open(&pfad)
    } else {
        std::fs::File::create(&pfad)
    };
    if let Ok(mut datei) = datei {
        if nach_update {
            let _ = writeln!(datei, "---- Neustart nach Update");
        }
        let geschrieben = datei.metadata().map(|m| m.len()).unwrap_or(0);
        let _ = PROTOKOLL.set(Mutex::new(Protokoll { datei, start: Instant::now(), geschrieben }));
    }
}

/// Schreibt eine Zeile sofort auf die Platte, damit sie auch bei einem Hänger da ist.
pub fn schreiben(text: impl AsRef<str>) {
    if let Some(p) = PROTOKOLL.get() {
        if let Ok(mut p) = p.lock() {
            let t = p.start.elapsed().as_secs_f32();
            if p.geschrieben > GRENZE {
                let _ = p.datei.set_len(0);
                let _ = p.datei.seek(SeekFrom::Start(0));
                let _ = writeln!(p.datei, "---- Protokoll war größer als 2 MB und beginnt von vorn");
                p.geschrieben = 0;
            }
            let zeile = format!("{t:8.3}  {}\n", text.as_ref());
            p.geschrieben += zeile.len() as u64;
            let _ = p.datei.write_all(zeile.as_bytes());
            let _ = p.datei.flush();
        }
    }
}

macro_rules! protokoll {
    ($($arg:tt)*) => { $crate::protokoll::schreiben(format!($($arg)*)) };
}
pub(crate) use protokoll;
