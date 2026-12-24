//! Updates von GitHub: neuestes Release eines Repos abfragen, exe laden, prüfen und austauschen.
//!
//! Die Umgebung prüft einmal beim Start. Eine laufende exe lässt sich unter Windows nicht
//! überschreiben, aber umbenennen: Die alte Datei wird zu `name.exe.alt`, die neue nimmt ihren
//! Platz ein. Übrig gebliebene alte Dateien löscht `aufraeumen` beim nächsten Start.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::time::Duration;

/// Ziel-ID der Umgebung selbst
pub const UMGEBUNG: &str = "umgebung";
/// Dateiname der Umgebung im Release
pub const UMGEBUNG_EXE: &str = "app-umgebung.exe";
/// Anfang der Meldung, wenn keine Verbindung zustande kommt
const NICHT_ERREICHBAR: &str = "GitHub nicht erreichbar";

/// Wo eine App ihre Updates herbekommt
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Quelle {
    /// `besitzer/repo`
    pub repo: String,
    /// Name der exe im Release, wenn er nicht dem Dateinamen entspricht
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset: Option<String>,
}

/// `besitzer/repo` aus einer Eingabe wie `besitzer/repo`, `https://github.com/besitzer/repo` oder einer Repo-Unterseite
pub fn repo_aus(text: &str) -> Option<String> {
    let t = text.trim().trim_end_matches('/');
    let t = t.trim_start_matches("https://").trim_start_matches("http://").trim_start_matches("www.");
    let t = t.strip_prefix("github.com/").unwrap_or(t);
    let mut teile = t.split('/');
    let besitzer = teile.next()?;
    let repo = teile.next()?;
    let repo = repo.strip_suffix(".git").unwrap_or(repo);
    let gueltig = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
    (gueltig(besitzer) && gueltig(repo)).then(|| format!("{besitzer}/{repo}"))
}

/// "build-42" wird zu "Build 42", andere Tags bleiben
pub fn build_text(tag: &str) -> String {
    match tag.strip_prefix("build-") {
        Some(n) => format!("Build {n}"),
        None => tag.to_string(),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub tag: String,
    pub asset_url: String,
    pub asset_name: String,
    pub groesse: u64,
    /// SHA-256 der exe in Kleinbuchstaben, wenn GitHub sie liefert
    pub digest: Option<String>,
    /// Text des Release, bei den Workflows die Commit-Nachricht
    pub notiz: String,
}

#[derive(Deserialize)]
struct ApiRelease {
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    assets: Vec<ApiAsset>,
}

#[derive(Deserialize)]
struct ApiAsset {
    name: String,
    url: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    digest: Option<String>,
}

/// Liest die Antwort von `releases/latest` und wählt die passende exe:
/// `wunsch` aus app.toml, sonst gleicher Name wie die vorhandene exe, sonst die einzige exe außer der Umgebung.
pub fn release_lesen(json: &str, wunsch: Option<&str>, exe_name: Option<&str>) -> Result<Release, String> {
    let r: ApiRelease = serde_json::from_str(json).map_err(|e| format!("Antwort von GitHub unlesbar · {e}"))?;
    let gleich = |a: &ApiAsset, n: &str| a.name.eq_ignore_ascii_case(n);
    let asset = if let Some(w) = wunsch {
        r.assets.iter().find(|a| gleich(a, w)).ok_or_else(|| format!("{w} fehlt im Release"))?
    } else if let Some(a) = exe_name.and_then(|n| r.assets.iter().find(|a| gleich(a, n))) {
        a
    } else {
        let exe: Vec<&ApiAsset> = r.assets.iter().filter(|a| a.name.to_lowercase().ends_with(".exe") && !gleich(a, UMGEBUNG_EXE)).collect();
        match exe.as_slice() {
            [a] => *a,
            [] => return Err("Keine exe im Release".into()),
            _ => return Err("Mehrere exe im Release · asset in app.toml angeben".into()),
        }
    };
    let digest = asset.digest.as_deref().and_then(|d| d.strip_prefix("sha256:")).map(|d| d.to_lowercase());
    Ok(Release {
        tag: r.tag_name,
        asset_url: asset.url.clone(),
        asset_name: asset.name.clone(),
        groesse: asset.size,
        digest,
        notiz: r.body.unwrap_or_default().trim().to_string(),
    })
}

/// Zugriff auf GitHub. Mit Token auch für private Repos.
pub struct Client {
    agent: ureq::Agent,
    token: Option<String>,
}

impl Client {
    pub fn neu(token: Option<String>) -> Client {
        use ureq::tls::{RootCerts, TlsConfig};
        let agent = ureq::Agent::config_builder()
            .user_agent(concat!("App-Umgebung/", env!("CARGO_PKG_VERSION")))
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_global(Some(Duration::from_secs(600)))
            .http_status_as_error(false)
            // Zertifikate aus dem System. Der Token geht bei der Weiterleitung zum Download nicht mit.
            .tls_config(TlsConfig::builder().root_certs(RootCerts::PlatformVerifier).build())
            .build()
            .into();
        Client { agent, token: token.filter(|t| !t.trim().is_empty()) }
    }

    fn anfrage(&self, url: &str, accept: &str) -> Result<ureq::http::Response<ureq::Body>, String> {
        let mut req = self.agent.get(url).header("Accept", accept).header("X-GitHub-Api-Version", "2022-11-28");
        if let Some(t) = &self.token {
            req = req.header("Authorization", format!("Bearer {}", t.trim()));
        }
        req.call().map_err(|e| format!("{NICHT_ERREICHBAR} · {e}"))
    }

    /// Neuestes Release eines Repos
    pub fn neuestes(&self, repo: &str, wunsch: Option<&str>, exe_name: Option<&str>) -> Result<Release, String> {
        let mut resp = self.anfrage(&format!("https://api.github.com/repos/{repo}/releases/latest"), "application/vnd.github+json")?;
        let status = resp.status().as_u16();
        let text = resp.body_mut().read_to_string().map_err(|e| format!("Antwort von GitHub unvollständig · {e}"))?;
        match status {
            200 => release_lesen(&text, wunsch, exe_name),
            404 if self.token.is_none() => Err("Kein Release gefunden · ein privates Repo braucht ein Token".into()),
            404 => Err("Kein Release gefunden oder kein Zugriff mit dem Token".into()),
            401 => Err("Token ungültig oder abgelaufen".into()),
            403 | 429 => Err("GitHub-Limit erreicht · beim nächsten Start erneut".into()),
            s => Err(format!("GitHub antwortet mit {s}")),
        }
    }

    /// Lädt die exe neben `ziel` als `name.download` und prüft Größe und Prüfsumme. Gibt den Pfad zurück.
    pub fn laden(&self, r: &Release, ziel: &Path) -> Result<PathBuf, String> {
        let mut resp = self.anfrage(&r.asset_url, "application/octet-stream")?;
        let status = resp.status().as_u16();
        if status != 200 {
            return Err(format!("Download antwortet mit {status}"));
        }
        let tmp = anhang(ziel, ".download");
        let fehler = |e: std::io::Error| format!("{} · {e}", tmp.display());
        let mut datei = std::fs::File::create(&tmp).map_err(fehler)?;
        let mut leser = resp.body_mut().with_config().limit(1 << 30).reader();
        let mut summe = Sha256::new();
        let mut buf = vec![0u8; 64 * 1024];
        let mut gesamt = 0u64;
        loop {
            let n = leser.read(&mut buf).map_err(|e| format!("Download abgebrochen · {e}"))?;
            if n == 0 {
                break;
            }
            summe.update(&buf[..n]);
            datei.write_all(&buf[..n]).map_err(fehler)?;
            gesamt += n as u64;
        }
        datei.flush().map_err(fehler)?;
        drop(datei);
        let summe = hex(&summe.finalize());
        let falsch = if r.groesse > 0 && gesamt != r.groesse {
            Some(format!("Download unvollständig · {gesamt} von {} Bytes", r.groesse))
        } else if r.digest.as_ref().is_some_and(|d| *d != summe) {
            Some("Prüfsumme stimmt nicht".to_string())
        } else {
            None
        };
        if let Some(f) = falsch {
            let _ = std::fs::remove_file(&tmp);
            return Err(f);
        }
        Ok(tmp)
    }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Hängt etwas an den Dateinamen an: `a.exe` wird zu `a.exe.alt`
fn anhang(p: &Path, endung: &str) -> PathBuf {
    let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    p.with_file_name(format!("{name}{endung}"))
}

pub fn sha256(p: &Path) -> std::io::Result<String> {
    let mut f = std::fs::File::open(p)?;
    let mut summe = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        summe.update(&buf[..n]);
    }
    Ok(hex(&summe.finalize()))
}

/// Setzt `neu` an die Stelle von `exe`. Läuft `exe` gerade, wird sie nur umbenannt und beim nächsten Start gelöscht.
pub fn austauschen(exe: &Path, neu: &Path) -> std::io::Result<()> {
    let mut alt = anhang(exe, ".alt");
    let mut n = 1;
    while alt.exists() && std::fs::remove_file(&alt).is_err() {
        n += 1;
        alt = anhang(exe, &format!(".alt{n}"));
    }
    let war_da = exe.exists();
    if war_da {
        std::fs::rename(exe, &alt)?;
    }
    if let Err(e) = std::fs::rename(neu, exe) {
        if war_da {
            let _ = std::fs::rename(&alt, exe);
        }
        return Err(e);
    }
    let _ = std::fs::remove_file(&alt);
    Ok(())
}

/// Löscht alte und halb geladene Dateien im Ordner und eine Ebene darunter.
pub fn aufraeumen(dir: &Path) {
    let weg = |p: &Path| {
        let n = p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        let alt = n.rsplit_once(".alt").is_some_and(|(vorne, zahl)| vorne.ends_with(".exe") && zahl.chars().all(|c| c.is_ascii_digit()));
        if alt || n.ends_with(".exe.download") {
            let _ = std::fs::remove_file(p);
        }
    };
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            if let Ok(rd2) = std::fs::read_dir(&p) {
                for e2 in rd2.flatten() {
                    weg(&e2.path());
                }
            }
        } else {
            weg(&p);
        }
    }
}

/// Gespeichert in `updates.json` neben den Einstellungen
#[derive(Serialize, Deserialize, Default, Debug, PartialEq)]
#[serde(default)]
pub struct Stand {
    /// App-ID zu Quelle, für Apps, die über "Von GitHub hinzufügen" verknüpft wurden
    pub verknuepft: BTreeMap<String, Quelle>,
    /// Ziel-ID zu zuletzt installiertem Tag. Nur nötig, wenn GitHub keine Prüfsumme liefert.
    pub installiert: BTreeMap<String, String>,
    /// Installierte Updates, die auf der Startseite unter "Neu" stehen, bis der Nutzer sie wegklickt
    pub neu: Vec<Neuigkeit>,
}

/// Ein installiertes Update mit dem Text seines Release
#[derive(Serialize, Deserialize, Default, Debug, PartialEq, Clone)]
#[serde(default)]
pub struct Neuigkeit {
    pub id: String,
    pub tag: String,
    pub notiz: String,
}

impl Stand {
    /// Merkt sich ein installiertes Update für "Neu". Pro Ziel zählt nur das letzte.
    pub fn neuigkeit(&mut self, id: &str, tag: &str, notiz: &str) {
        self.neu.retain(|n| n.id != id);
        self.neu.push(Neuigkeit { id: id.into(), tag: tag.into(), notiz: notiz.into() });
    }
}

impl Stand {
    pub fn laden(dir: &Path) -> Stand {
        std::fs::read_to_string(dir.join("updates.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    pub fn speichern(&self, dir: &Path) {
        let _ = std::fs::create_dir_all(dir);
        if let Ok(t) = serde_json::to_string_pretty(self) {
            let tmp = dir.join("updates.json.tmp");
            if std::fs::write(&tmp, t).is_ok() {
                let _ = std::fs::rename(tmp, dir.join("updates.json"));
            }
        }
    }
}

/// Etwas, das aktualisiert werden kann: die Umgebung oder eine App
#[derive(Clone, Debug)]
pub struct Ziel {
    pub id: String,
    pub exe: PathBuf,
    pub quelle: Quelle,
    pub installiert: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Zustand {
    Pruefe,
    /// Tag des aktuellen Release
    Aktuell(String),
    Laedt(String),
    /// Neues Tag ist installiert
    Installiert(String),
    Fehler(String),
}

pub enum Meldung {
    Ziel(String, Zustand),
    /// Text des gerade installierten Release: Ziel, Tag, Text
    Notiz(String, String, String),
    /// Alle Ziele geprüft
    Fertig,
    /// Ergebnis von "Von GitHub hinzufügen": App-ID, Quelle und Tag
    Hinzugefuegt(Result<(String, Quelle, String), String>),
}

/// Prüft alle Ziele nacheinander im Hintergrund und installiert gefundene Updates.
pub fn pruefen(ziele: Vec<Ziel>, token: Option<String>, tx: Sender<Meldung>, weck: impl Fn() + Send + 'static) {
    std::thread::spawn(move || {
        let c = Client::neu(token);
        // Ist GitHub gar nicht erreichbar, etwa ohne Internet, gilt das für alle: nicht auf jede Zeitüberschreitung warten
        let mut offline: Option<String> = None;
        for z in ziele {
            let melde = |zu: Zustand| {
                crate::protokoll::schreiben(format!("Update {} · {zu:?}", z.id));
                let _ = tx.send(Meldung::Ziel(z.id.clone(), zu));
                weck();
            };
            if let Some(e) = &offline {
                melde(Zustand::Fehler(e.clone()));
                continue;
            }
            melde(Zustand::Pruefe);
            let exe_name = z.exe.file_name().map(|n| n.to_string_lossy().to_string());
            let r = match c.neuestes(&z.quelle.repo, z.quelle.asset.as_deref(), exe_name.as_deref()) {
                Ok(r) => r,
                Err(e) => {
                    if e.starts_with(NICHT_ERREICHBAR) {
                        offline = Some(e.clone());
                    }
                    melde(Zustand::Fehler(e));
                    continue;
                }
            };
            let aktuell = match &r.digest {
                Some(d) => sha256(&z.exe).is_ok_and(|s| s == *d),
                None => z.installiert.as_deref() == Some(r.tag.as_str()),
            };
            if aktuell {
                melde(Zustand::Aktuell(r.tag));
                continue;
            }
            melde(Zustand::Laedt(r.tag.clone()));
            let ergebnis = c.laden(&r, &z.exe).and_then(|tmp| austauschen(&z.exe, &tmp).map_err(|e| format!("Austausch fehlgeschlagen · {e}")));
            match ergebnis {
                Ok(()) => {
                    // Zuerst der Text, damit er gespeichert ist, bevor die Umgebung neu startet
                    let _ = tx.send(Meldung::Notiz(z.id.clone(), r.tag.clone(), r.notiz.clone()));
                    melde(Zustand::Installiert(r.tag));
                }
                Err(e) => melde(Zustand::Fehler(e)),
            }
        }
        let _ = tx.send(Meldung::Fertig);
        weck();
    });
}

/// Installiert die exe aus dem neuesten Release eines Repos in den App-Ordner.
/// Liegt dort schon eine exe mit demselben Namen, wird sie ersetzt und verknüpft.
pub fn hinzufuegen(
    eingabe: String,
    apps: PathBuf,
    vorhandene: Vec<PathBuf>,
    token: Option<String>,
    tx: Sender<Meldung>,
    weck: impl Fn() + Send + 'static,
) {
    std::thread::spawn(move || {
        let ergebnis = (|| {
            let repo = repo_aus(&eingabe).ok_or("Kein GitHub-Repo erkannt · Form besitzer/repo")?;
            let c = Client::neu(token);
            let r = c.neuestes(&repo, None, None)?;
            let ziel = vorhandene
                .iter()
                .find(|p| p.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(&r.asset_name)))
                .cloned()
                .unwrap_or_else(|| apps.join(repo.split('/').nth(1).unwrap_or("App")).join(&r.asset_name));
            if let Some(dir) = ziel.parent() {
                std::fs::create_dir_all(dir).map_err(|e| format!("{} · {e}", dir.display()))?;
            }
            let tmp = c.laden(&r, &ziel)?;
            austauschen(&ziel, &tmp).map_err(|e| format!("Austausch fehlgeschlagen · {e}"))?;
            Ok((crate::katalog::id_fuer(&apps, &ziel), Quelle { repo, asset: None }, r.tag))
        })();
        crate::protokoll::schreiben(format!("Von GitHub hinzufügen {eingabe} · {:?}", ergebnis.as_ref().map(|e| &e.0)));
        let _ = tx.send(Meldung::Hinzugefuegt(ergebnis));
        weck();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ordner(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("app-umgebung-upd-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn repos_erkennen() {
        assert_eq!(repo_aus("derBarbar03/Deal-App").as_deref(), Some("derBarbar03/Deal-App"));
        assert_eq!(repo_aus(" https://github.com/derBarbar03/Deal-App/ ").as_deref(), Some("derBarbar03/Deal-App"));
        assert_eq!(repo_aus("github.com/a/b.git").as_deref(), Some("a/b"));
        assert_eq!(repo_aus("https://github.com/a/b/releases/latest").as_deref(), Some("a/b"));
        assert_eq!(repo_aus("Deal-App"), None);
        assert_eq!(repo_aus("a b/c"), None);
        assert_eq!(build_text("build-42"), "Build 42");
        assert_eq!(build_text("v1.2"), "v1.2");
    }

    const JSON: &str = r#"{"tag_name":"build-7","name":"Build 7","body":" Neue Funktion\n\nDetails ","assets":[
        {"name":"app-umgebung.exe","url":"https://api.github.com/a/1","size":10,"digest":"sha256:ABCDEF"},
        {"name":"vorlage-app.exe","url":"https://api.github.com/a/2","size":20,"digest":null},
        {"name":"notizen.txt","url":"https://api.github.com/a/3","size":1}]}"#;

    #[test]
    fn asset_waehlen() {
        let r = release_lesen(JSON, None, Some("APP-UMGEBUNG.exe")).unwrap();
        assert_eq!(r.tag, "build-7");
        assert_eq!(r.notiz, "Neue Funktion\n\nDetails");
        assert_eq!(r.asset_url, "https://api.github.com/a/1");
        assert_eq!(r.digest.as_deref(), Some("abcdef"));
        // Ohne passenden Namen: die einzige exe außer der Umgebung
        let r = release_lesen(JSON, None, Some("andere.exe")).unwrap();
        assert_eq!(r.asset_name, "vorlage-app.exe");
        assert_eq!(r.digest, None);
        let r = release_lesen(JSON, Some("notizen.txt"), None).unwrap();
        assert_eq!(r.groesse, 1);
        assert!(release_lesen(JSON, Some("fehlt.exe"), None).is_err());
        let zwei = r#"{"tag_name":"x","assets":[{"name":"a.exe","url":"u"},{"name":"b.exe","url":"v"}]}"#;
        assert!(release_lesen(zwei, None, None).unwrap_err().starts_with("Mehrere"));
        assert!(release_lesen(r#"{"tag_name":"x","assets":[]}"#, None, None).is_err());
    }

    #[test]
    fn austauschen_und_aufraeumen() {
        let d = ordner("tausch");
        let exe = d.join("app.exe");
        std::fs::write(&exe, "alt").unwrap();
        std::fs::write(d.join("app.exe.download"), "neu").unwrap();
        austauschen(&exe, &d.join("app.exe.download")).unwrap();
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "neu");
        assert!(!d.join("app.exe.alt").exists());
        assert!(!d.join("app.exe.download").exists());
        // Neue Datei ohne Vorgänger
        let neu = d.join("sub").join("b.exe");
        std::fs::create_dir_all(neu.parent().unwrap()).unwrap();
        std::fs::write(d.join("sub/b.exe.download"), "b").unwrap();
        austauschen(&neu, &d.join("sub/b.exe.download")).unwrap();
        assert_eq!(std::fs::read_to_string(&neu).unwrap(), "b");
        // Reste werden gelöscht, andere Dateien bleiben
        for n in ["sub/b.exe.alt", "sub/b.exe.alt2", "x.exe.download", "LIESMICH.txt", "daten.alt"] {
            std::fs::write(d.join(n), "x").unwrap();
        }
        aufraeumen(&d);
        assert!(!d.join("sub/b.exe.alt").exists());
        assert!(!d.join("sub/b.exe.alt2").exists());
        assert!(!d.join("x.exe.download").exists());
        assert!(d.join("LIESMICH.txt").exists());
        assert!(d.join("daten.alt").exists());
        assert_eq!(sha256(&neu).unwrap(), "3e23e8160039594a33894f6564e1b1348bbd7a0088d42c4acb73eeaed59c009d");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Unter Windows: die exe eines laufenden Programms austauschen
    #[cfg(windows)]
    #[test]
    fn laufende_exe_austauschen() {
        let d = ordner("laufend");
        let exe = d.join("warten.exe");
        std::fs::copy(r"C:\Windows\System32\PING.EXE", &exe).unwrap();
        let mut kind = std::process::Command::new(&exe).args(["-n", "8", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        std::thread::sleep(Duration::from_millis(300));
        // Überschreiben geht nicht, solange es läuft
        assert!(std::fs::write(&exe, "neu").is_err());
        std::fs::write(d.join("warten.exe.download"), "neu").unwrap();
        austauschen(&exe, &d.join("warten.exe.download")).unwrap();
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "neu");
        assert!(matches!(kind.try_wait(), Ok(None)), "Programm läuft weiter");
        assert!(d.join("warten.exe.alt").exists(), "alte Datei bleibt, solange sie läuft");
        let _ = kind.kill();
        let _ = kind.wait();
        aufraeumen(&d);
        assert!(!d.join("warten.exe.alt").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Echter Download aus einem Release, nur auf Wunsch:
    /// `UPDATE_TEST_REPO=besitzer/repo APP_UMGEBUNG_TOKEN=… cargo test -- --ignored hinzufuegen_echt`
    #[test]
    #[ignore]
    fn hinzufuegen_echt() {
        let Ok(repo) = std::env::var("UPDATE_TEST_REPO") else { return };
        let d = ordner("echt");
        let (tx, rx) = std::sync::mpsc::channel();
        hinzufuegen(repo.clone(), d.clone(), vec![], std::env::var("APP_UMGEBUNG_TOKEN").ok(), tx, || {});
        let Meldung::Hinzugefuegt(ergebnis) = rx.recv_timeout(Duration::from_secs(300)).unwrap() else { panic!("falsche Meldung") };
        let (id, quelle, tag) = ergebnis.unwrap();
        let exe = d.join(&id);
        assert!(exe.is_file(), "{id}");
        assert_eq!(quelle.repo, repo);
        assert!(tag.starts_with("build-"), "{tag}");
        // Gleiche Datei wie im Release: ein zweiter Durchgang findet sie aktuell
        let r = Client::neu(std::env::var("APP_UMGEBUNG_TOKEN").ok()).neuestes(&repo, None, None).unwrap();
        assert_eq!(Some(sha256(&exe).unwrap()), r.digest);
        println!("{id} · {tag} · {} Bytes", std::fs::metadata(&exe).unwrap().len());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn stand_speichern() {
        let d = ordner("stand");
        let mut s = Stand::default();
        s.verknuepft.insert("deal-app.exe".into(), Quelle { repo: "a/b".into(), asset: None });
        s.installiert.insert(UMGEBUNG.into(), "build-3".into());
        s.neuigkeit("a", "build-1", "eins");
        s.neuigkeit("a", "build-2", "zwei");
        assert_eq!(s.neu.len(), 1, "pro Ziel nur das letzte");
        assert_eq!(s.neu[0].tag, "build-2");
        s.speichern(&d);
        assert_eq!(Stand::laden(&d), s);
        let _ = std::fs::remove_dir_all(&d);
    }
}
