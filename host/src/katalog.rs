//! Findet die Apps im App-Ordner.
//!
//! Eine App ist
//! - eine `.exe` direkt im Ordner, oder
//! - ein Unterordner mit genau einer `.exe`, oder mit einer `.exe`, die so heißt wie der Ordner, oder
//! - ein Unterordner mit `app.toml`, die die `.exe` nennt.
//!
//! Unter Windows zählen ohne `app.toml` nur Programme mit Fenster (PE-Subsystem GUI),
//! Konsolenprogramme wie `deal-server.exe` werden übersprungen.
//!
//! Die Update-Quelle einer App kommt aus `github = "besitzer/repo"` in `app.toml`, aus einer
//! Verknüpfung über "Von GitHub hinzufügen" oder aus dem Feld `Repository` in den Versionsinfos der exe.

use crate::updates::{repo_aus, Quelle};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const MANIFEST: &str = "app.toml";

#[derive(Clone, Debug)]
pub struct Bild {
    pub breite: usize,
    pub hoehe: usize,
    pub rgba: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct AppEintrag {
    /// Pfad der exe relativ zum App-Ordner, klein, mit `/`. Bleibt gleich, solange die Datei liegen bleibt.
    pub id: String,
    pub name: String,
    pub beschreibung: String,
    pub exe: PathBuf,
    pub args: Vec<String>,
    /// Als Tab einbetten. `false` startet die App in ihrem eigenen Fenster.
    pub einbetten: bool,
    pub icon: Option<Bild>,
    /// GitHub-Repo für Updates
    pub quelle: Option<Quelle>,
}

#[derive(Default)]
pub struct Katalog {
    pub apps: Vec<AppEintrag>,
    /// Dinge im Ordner, die wie eine App aussehen, aber nicht geladen wurden
    pub hinweise: Vec<String>,
}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Manifest {
    name: Option<String>,
    beschreibung: Option<String>,
    exe: Option<String>,
    args: Vec<String>,
    einbetten: Option<bool>,
    icon: Option<String>,
    /// `besitzer/repo` für Updates
    github: Option<String>,
    /// Name der exe im Release, wenn er nicht dem Dateinamen entspricht
    asset: Option<String>,
}

/// Pfad der exe relativ zum App-Ordner, klein, mit `/`
pub fn id_fuer(basis: &Path, exe: &Path) -> String {
    exe.strip_prefix(basis).unwrap_or(exe).to_string_lossy().replace('\\', "/").to_lowercase()
}

/// Liest den App-Ordner. `eigene_exe` ist die Umgebung selbst, sie wird nie als App geladen.
/// `verknuepft` ordnet App-IDs ein GitHub-Repo zu.
pub fn einlesen(ordner: &Path, eigene_exe: Option<&Path>, verknuepft: &BTreeMap<String, Quelle>) -> Katalog {
    let mut k = Katalog::default();
    let Ok(rd) = std::fs::read_dir(ordner) else { return k };
    let mut eintraege: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    eintraege.sort();
    let eigene = eigene_exe.and_then(|p| p.canonicalize().ok());
    for pfad in eintraege {
        let name = pfad.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        if name.starts_with('.') {
            continue;
        }
        if pfad.is_dir() {
            match ordner_lesen(ordner, &pfad, verknuepft) {
                Ok(Some(app)) => k.apps.push(app),
                Ok(None) => {}
                Err(h) => k.hinweise.push(h),
            }
        } else if ist_programm(&pfad) {
            if eigene.is_some() && pfad.canonicalize().ok() == eigene {
                continue;
            }
            match art(&pfad) {
                Art::Fenster => k.apps.push(eintrag(ordner, &pfad, Manifest::default(), None, verknuepft)),
                Art::Konsole => k.hinweise.push(format!("{name}: Konsolenprogramm, übersprungen")),
                Art::Unbekannt => k.hinweise.push(format!("{name}: kein gültiges Programm")),
            }
        }
    }
    k.apps.sort_by_key(|a| a.name.to_lowercase());
    k
}

fn ordner_lesen(basis: &Path, dir: &Path, verknuepft: &BTreeMap<String, Quelle>) -> Result<Option<AppEintrag>, String> {
    let dname = dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let manifest_pfad = dir.join(MANIFEST);
    let manifest: Manifest = if manifest_pfad.is_file() {
        let text = std::fs::read_to_string(&manifest_pfad).map_err(|e| format!("{dname}/{MANIFEST}: {e}"))?;
        toml::from_str(&text).map_err(|e| format!("{dname}/{MANIFEST}: {}", e.message()))?
    } else {
        Manifest::default()
    };
    let hat_manifest = manifest_pfad.is_file();
    let exe = match &manifest.exe {
        Some(e) => {
            let p = dir.join(e);
            if !p.is_file() {
                return Err(format!("{dname}: {e} fehlt"));
            }
            p
        }
        None => {
            let mut kandidaten: Vec<PathBuf> = std::fs::read_dir(dir)
                .map_err(|e| format!("{dname}: {e}"))?
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_file() && ist_programm(p) && art(p) == Art::Fenster)
                .collect();
            kandidaten.sort();
            let schluessel = |s: &str| s.to_lowercase().replace(['-', '_', ' '], "");
            let passend = kandidaten
                .iter()
                .find(|p| p.file_stem().map(|s| schluessel(&s.to_string_lossy())) == Some(schluessel(&dname)))
                .cloned();
            match (passend, kandidaten.len()) {
                (Some(p), _) => p,
                (None, 1) => kandidaten.remove(0),
                (None, 0) if hat_manifest => return Err(format!("{dname}: keine exe gefunden")),
                (None, 0) => return Ok(None),
                (None, _) => return Err(format!("{dname}: mehrere exe, {MANIFEST} mit exe = \"…\" anlegen")),
            }
        }
    };
    let icon = manifest.icon.as_ref().and_then(|i| png_laden(&dir.join(i)));
    if let Some(g) = &manifest.github {
        if repo_aus(g).is_none() {
            return Err(format!("{dname}/{MANIFEST}: github = \"{g}\" ist kein Repo der Form besitzer/repo"));
        }
    }
    Ok(Some(eintrag(basis, &exe, manifest, icon, verknuepft)))
}

fn eintrag(basis: &Path, exe: &Path, m: Manifest, icon: Option<Bild>, verknuepft: &BTreeMap<String, Quelle>) -> AppEintrag {
    let id = id_fuer(basis, exe);
    let info = crate::fenster::exe_info(exe);
    let (produkt, beschreibung) = (info.produkt, info.beschreibung);
    let quelle = m
        .github
        .as_deref()
        .and_then(repo_aus)
        .map(|repo| Quelle { repo, asset: m.asset.clone() })
        .or_else(|| verknuepft.get(&id).cloned())
        .or_else(|| info.repository.as_deref().and_then(repo_aus).map(|repo| Quelle { repo, asset: None }));
    let stamm = exe.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let name = m.name.or(produkt).filter(|n| !n.trim().is_empty()).unwrap_or_else(|| huebsch(&stamm));
    let beschreibung = m.beschreibung.or_else(|| beschreibung.map(|b| ohne_namen(&b, &name))).filter(|b| *b != name).unwrap_or_default();
    AppEintrag {
        id,
        name,
        beschreibung,
        exe: exe.to_path_buf(),
        args: m.args,
        einbetten: m.einbetten.unwrap_or(true),
        icon: icon.or_else(|| crate::fenster::exe_icon(exe)),
        quelle,
    }
}

/// "PC-Check – Kleinanzeigen PC-Bewertung" wird zu "Kleinanzeigen PC-Bewertung", wenn die App PC-Check heißt.
fn ohne_namen(beschreibung: &str, name: &str) -> String {
    for trenner in [" – ", " - ", " · ", ": "] {
        if let Some(rest) = beschreibung.strip_prefix(&format!("{name}{trenner}")) {
            return rest.trim().to_string();
        }
    }
    beschreibung.trim().to_string()
}

/// "deal-app" wird zu "Deal-App", "mein_tool" zu "Mein Tool"
pub fn huebsch(stamm: &str) -> String {
    let mut out = String::new();
    let mut gross = true;
    for c in stamm.replace('_', " ").chars() {
        if gross {
            out.extend(c.to_uppercase());
        } else {
            out.push(c);
        }
        gross = c == ' ' || c == '-';
    }
    out
}

/// `.exe`, unter Linux auch jede ausführbare Datei
fn ist_programm(p: &Path) -> bool {
    let exe = p.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe"));
    if exe || cfg!(windows) {
        return exe;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let ausfuehrbar = p.metadata().map(|m| m.permissions().mode() & 0o111 != 0).unwrap_or(false);
        let endung = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        ausfuehrbar && !matches!(endung.as_str(), "so" | "dll" | "txt" | "toml" | "png" | "json")
    }
    #[cfg(not(unix))]
    false
}

#[derive(PartialEq, Debug)]
enum Art {
    Fenster,
    Konsole,
    Unbekannt,
}

/// Unter Windows: Fenster- oder Konsolenprogramm laut PE-Kopf. Anderswo zählt jedes ausführbare Programm.
fn art(p: &Path) -> Art {
    let ist_exe = p.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe"));
    if !ist_exe {
        return if cfg!(windows) { Art::Unbekannt } else { Art::Fenster };
    }
    use std::io::Read;
    let mut kopf = vec![0u8; 4096];
    let n = std::fs::File::open(p).and_then(|mut f| f.read(&mut kopf)).unwrap_or(0);
    kopf.truncate(n);
    match pe_subsystem(&kopf) {
        Some(2) => Art::Fenster,
        Some(3) => Art::Konsole,
        _ => Art::Unbekannt,
    }
}

/// Subsystem aus dem PE-Kopf: 2 = Fenster, 3 = Konsole
pub fn pe_subsystem(b: &[u8]) -> Option<u16> {
    let u16_at = |i: usize| b.get(i..i + 2).map(|s| u16::from_le_bytes([s[0], s[1]]));
    let u32_at = |i: usize| b.get(i..i + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]));
    if b.get(0..2)? != b"MZ" {
        return None;
    }
    let pe = u32_at(0x3c)? as usize;
    if b.get(pe..pe + 4)? != b"PE\0\0" {
        return None;
    }
    let opt = pe + 24;
    match u16_at(opt)? {
        0x10b | 0x20b => u16_at(opt + 68),
        _ => None,
    }
}

fn png_laden(p: &Path) -> Option<Bild> {
    let img = image::open(p).ok()?.into_rgba8();
    let (w, h) = img.dimensions();
    Some(Bild { breite: w as usize, hoehe: h as usize, rgba: img.into_raw() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pe(subsystem: u16) -> Vec<u8> {
        let mut b = vec![0u8; 512];
        b[0..2].copy_from_slice(b"MZ");
        b[0x3c..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        b[0x80..0x84].copy_from_slice(b"PE\0\0");
        let opt = 0x80 + 24;
        b[opt..opt + 2].copy_from_slice(&0x20bu16.to_le_bytes());
        b[opt + 68..opt + 70].copy_from_slice(&subsystem.to_le_bytes());
        b
    }

    fn ordner(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("app-umgebung-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn subsystem_lesen() {
        assert_eq!(pe_subsystem(&pe(2)), Some(2));
        assert_eq!(pe_subsystem(&pe(3)), Some(3));
        assert_eq!(pe_subsystem(b"MZ"), None);
        assert_eq!(pe_subsystem(b"\x7fELF"), None);
    }

    #[test]
    fn namen() {
        assert_eq!(huebsch("deal-app"), "Deal-App");
        assert_eq!(huebsch("mein_tool"), "Mein Tool");
        assert_eq!(ohne_namen("PC-Check – Kleinanzeigen PC-Bewertung", "PC-Check"), "Kleinanzeigen PC-Bewertung");
        assert_eq!(ohne_namen("Etwas anderes", "PC-Check"), "Etwas anderes");
    }

    #[test]
    fn ordner_einlesen() {
        let d = ordner("einlesen");
        // Einzelne exe mit Fenster und eine Konsolen-exe
        std::fs::write(d.join("pc-check.exe"), pe(2)).unwrap();
        std::fs::write(d.join("deal-server.exe"), pe(3)).unwrap();
        // Ordner mit einer exe
        std::fs::create_dir(d.join("Deal-App")).unwrap();
        std::fs::write(d.join("Deal-App/deal-app.exe"), pe(2)).unwrap();
        std::fs::write(d.join("Deal-App/updater.exe"), pe(2)).unwrap();
        // Ordner mit Manifest
        std::fs::create_dir(d.join("tool")).unwrap();
        std::fs::write(d.join("tool/a.exe"), pe(2)).unwrap();
        std::fs::write(d.join("tool/b.exe"), pe(2)).unwrap();
        std::fs::write(
            d.join("tool/app.toml"),
            "name = \"Mein Tool\"\nexe = \"b.exe\"\neinbetten = false\nargs = [\"--x\"]\ngithub = \"https://github.com/a/tool\"\nasset = \"tool.exe\"\n",
        )
        .unwrap();
        // Ordner mit zwei exe ohne Manifest
        std::fs::create_dir(d.join("unklar")).unwrap();
        std::fs::write(d.join("unklar/a.exe"), pe(2)).unwrap();
        std::fs::write(d.join("unklar/b.exe"), pe(2)).unwrap();
        // Ordner ohne Programm wird still ignoriert
        std::fs::create_dir(d.join("daten")).unwrap();
        std::fs::write(d.join("LIESMICH.txt"), "x").unwrap();

        let mut verknuepft = BTreeMap::new();
        verknuepft.insert("pc-check.exe".to_string(), Quelle { repo: "derBarbar03/kleinanzeigen-pc-check".into(), asset: None });
        let k = einlesen(&d, None, &verknuepft);
        let namen: Vec<&str> = k.apps.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(namen, ["Deal-App", "Mein Tool", "Pc-Check"]);
        let tool = k.apps.iter().find(|a| a.name == "Mein Tool").unwrap();
        assert!(tool.exe.ends_with("b.exe"));
        assert!(!tool.einbetten);
        assert_eq!(tool.args, ["--x"]);
        assert_eq!(tool.id, "tool/b.exe");
        assert_eq!(tool.quelle, Some(Quelle { repo: "a/tool".into(), asset: Some("tool.exe".into()) }));
        let pc = k.apps.iter().find(|a| a.id == "pc-check.exe").unwrap();
        assert_eq!(pc.quelle.as_ref().map(|q| q.repo.as_str()), Some("derBarbar03/kleinanzeigen-pc-check"));
        assert_eq!(k.apps.iter().find(|a| a.name == "Deal-App").unwrap().quelle, None);
        assert!(k.apps.iter().find(|a| a.name == "Deal-App").unwrap().exe.ends_with("deal-app.exe"));
        assert_eq!(k.hinweise.len(), 2, "{:?}", k.hinweise);
        assert!(k.hinweise.iter().any(|h| h.starts_with("deal-server.exe")));
        assert!(k.hinweise.iter().any(|h| h.starts_with("unklar")));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn fehlerhaftes_manifest() {
        let d = ordner("manifest");
        std::fs::create_dir(d.join("x")).unwrap();
        std::fs::write(d.join("x/app.toml"), "nme = 1").unwrap();
        std::fs::create_dir(d.join("y")).unwrap();
        std::fs::write(d.join("y/y.exe"), pe(2)).unwrap();
        std::fs::write(d.join("y/app.toml"), "github = \"kein repo\"").unwrap();
        let k = einlesen(&d, None, &BTreeMap::new());
        assert!(k.apps.is_empty());
        assert_eq!(k.hinweise.len(), 2, "{:?}", k.hinweise);
        let _ = std::fs::remove_dir_all(&d);
    }
}
