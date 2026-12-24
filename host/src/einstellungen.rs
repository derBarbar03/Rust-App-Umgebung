//! Einstellungen der Umgebung, gespeichert als JSON im Konfigurationsordner des Nutzers.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Einstellungen {
    /// Eigene Akzentfarbe, sonst die Windows-Farbe
    pub akzent: Option<[u8; 3]>,
    /// Anderer App-Ordner statt `apps` neben der exe
    pub app_ordner: Option<PathBuf>,
    /// Beim Start die Apps öffnen, die beim letzten Beenden offen waren
    pub tabs_wiederherstellen: bool,
    pub offene_tabs: Vec<String>,
    pub aktiver_tab: Option<String>,
    /// Beim Start einmal auf GitHub nach Updates suchen und sie installieren
    pub updates_beim_start: bool,
    /// GitHub-Token für private Repos, mit DPAPI für den Windows-Nutzer verschlüsselt, als Hex
    pub github_token: Option<String>,
    /// Beim Anmelden an Windows starten
    pub mit_windows_starten: bool,
    /// Schließen versteckt die Umgebung im Infobereich, die Apps laufen weiter
    pub infobereich: bool,
    /// Abgestürzte Apps nach kurzer Pause neu starten, höchstens dreimal in zehn Minuten
    pub abstuerze_neu_starten: bool,
    /// Strg+Alt+Leertaste holt die Umgebung von überall nach vorn oder versteckt sie
    pub kuerzel: bool,
}

impl Default for Einstellungen {
    fn default() -> Self {
        Einstellungen {
            akzent: None,
            app_ordner: None,
            tabs_wiederherstellen: true,
            offene_tabs: Vec::new(),
            aktiver_tab: None,
            updates_beim_start: true,
            github_token: None,
            mit_windows_starten: false,
            infobereich: false,
            abstuerze_neu_starten: true,
            kuerzel: false,
        }
    }
}

/// Ordner für Einstellungen. `APP_UMGEBUNG_KONFIG` ersetzt ihn, etwa für Tests.
pub fn konfig_ordner() -> PathBuf {
    if let Some(d) = std::env::var_os("APP_UMGEBUNG_KONFIG") {
        return PathBuf::from(d);
    }
    dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("Rust-App-Umgebung")
}

impl Einstellungen {
    pub fn laden(dir: &Path) -> Einstellungen {
        std::fs::read_to_string(dir.join("einstellungen.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    /// Token im Klartext. `APP_UMGEBUNG_TOKEN` ersetzt ihn, etwa für Tests.
    pub fn token(&self) -> Option<String> {
        if let Ok(t) = std::env::var("APP_UMGEBUNG_TOKEN") {
            return Some(t).filter(|t| !t.trim().is_empty());
        }
        let hex = self.github_token.as_deref()?;
        let bytes: Option<Vec<u8>> = (0..hex.len()).step_by(2).map(|i| hex.get(i..i + 2).and_then(|b| u8::from_str_radix(b, 16).ok())).collect();
        let klar = crate::fenster::entschuetzen(&bytes?)?;
        String::from_utf8(klar).ok().filter(|t| !t.trim().is_empty())
    }

    /// Speichert den Token verschlüsselt. Leer löscht ihn.
    pub fn token_setzen(&mut self, klar: &str) {
        let klar = klar.trim();
        self.github_token = if klar.is_empty() {
            None
        } else {
            crate::fenster::schuetzen(klar.as_bytes()).map(|b| b.iter().map(|x| format!("{x:02x}")).collect())
        };
    }

    pub fn speichern(&self, dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        let tmp = dir.join("einstellungen.json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(self)?)?;
        std::fs::rename(tmp, dir.join("einstellungen.json"))
    }
}

/// App-Ordner: `APP_UMGEBUNG_ORDNER`, sonst Einstellung, sonst `apps` neben der exe.
pub fn app_ordner(e: &Einstellungen) -> PathBuf {
    if let Some(d) = std::env::var_os("APP_UMGEBUNG_ORDNER") {
        return PathBuf::from(d);
    }
    if let Some(d) = &e.app_ordner {
        return d.clone();
    }
    standard_ordner()
}

pub fn standard_ordner() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("apps"))).unwrap_or_else(|| PathBuf::from("apps"))
}

/// Legt den App-Ordner mit einer kurzen Anleitung an, falls er fehlt.
pub fn ordner_anlegen(dir: &Path) {
    if dir.exists() {
        return;
    }
    if std::fs::create_dir_all(dir).is_ok() {
        let _ = std::fs::write(dir.join("LIESMICH.txt"), LIESMICH);
    }
}

const LIESMICH: &str = include_str!("../apps-LIESMICH.txt");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speichern_und_laden() {
        let d = std::env::temp_dir().join(format!("app-umgebung-einst-{}", std::process::id()));
        let mut e = Einstellungen::default();
        assert_eq!(Einstellungen::laden(&d), e);
        e.akzent = Some([1, 2, 3]);
        e.offene_tabs = vec!["pc-check.exe".into()];
        e.speichern(&d).unwrap();
        assert_eq!(Einstellungen::laden(&d), e);
        // Fehlende Felder aus älteren Versionen bekommen den Standard
        std::fs::write(d.join("einstellungen.json"), "{\"akzent\":[9,9,9]}").unwrap();
        let mut alt = Einstellungen::laden(&d);
        assert_eq!(alt.akzent, Some([9, 9, 9]));
        assert!(alt.tabs_wiederherstellen);
        assert!(alt.updates_beim_start);
        // Token hin und zurück, leer löscht ihn
        if std::env::var("APP_UMGEBUNG_TOKEN").is_err() {
            alt.token_setzen(" geheim ");
            assert_ne!(alt.github_token.as_deref(), Some("geheim"));
            assert_eq!(alt.token().as_deref(), Some("geheim"));
            alt.token_setzen("");
            assert_eq!(alt.token(), None);
        }
        let _ = std::fs::remove_dir_all(&d);
    }
}
