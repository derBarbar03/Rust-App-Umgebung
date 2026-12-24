//! Oberfläche der Umgebung: Tab-Leiste oben, Startseite mit allen Apps, Einstellungen.
//! Ein App-Tab zeigt das eingebettete Fenster der App, sonst eine Statusseite.

use crate::einstellungen::{self, Einstellungen};
use crate::fenster::{self, Hwnd, Job};
use crate::infobereich::{self, Infobereich};
use crate::katalog::{self, AppEintrag, Katalog};
use crate::protokoll::protokoll;
use crate::prozess::{Prozess, Start};
use crate::umgebung::{befehl, theme, SDK_VERSION};
use crate::updates::{self, build_text, Meldung, Quelle, Ziel, UMGEBUNG, UMGEBUNG_EXE};
use eframe::egui::{self, pos2, vec2, Align2, Color32, CornerRadius, FontId, Key, Rect, RichText, Sense, Stroke, StrokeKind};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Befehl der Umgebung an sich selbst: Fenster zeigen, etwa von einem zweiten Start. Die Befehle der Apps stehen im SDK.
pub const ZEIGEN: usize = 4;
/// Befehl: Umgebung wirklich beenden, auch wenn Schließen sie nur versteckt
pub const BEENDEN: usize = 5;
/// Befehl vom systemweiten Tastenkürzel: Umgebung nach vorn holen oder, wenn sie vorn ist, wegstellen
pub const UMSCHALTEN: usize = 1000;
/// Befehl: aktiven Tab als eigenes Fenster lösen, für den Windows-Test
pub const LOESEN: usize = 1001;
/// Befehl: gelöstes Fenster des aktiven Tabs wieder einbetten, für den Windows-Test
pub const EINBETTEN: usize = 1002;
/// Pause vor dem Neustart einer abgestürzten App
const ABSTURZ_PAUSE: Duration = Duration::from_secs(3);
/// Höchstens so viele automatische Neustarts in `ABSTURZ_FENSTER`
const ABSTURZ_MAX: usize = 3;
const ABSTURZ_FENSTER: Duration = Duration::from_secs(600);

/// So lange wartet die Umgebung auf das Fenster einer App, bevor sie einen Hinweis zeigt
const FENSTER_FRIST: Duration = Duration::from_secs(30);
/// So lange darf sich eine App beim Schließen Zeit lassen
const SCHLIESS_FRIST: Duration = Duration::from_secs(8);
/// Höhe der Tab-Leiste
const LEISTE: f32 = 34.0;
const START_BREITE: f32 = 78.0;

#[derive(PartialEq, Clone, Copy)]
enum Seite {
    Apps,
    Einstellungen,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Zustand {
    /// Beim Start: wartet, bis die Update-Prüfung fertig ist, und startet dann mit der neuen Version
    Wartet,
    /// Prozess läuft, Fenster noch nicht gefunden
    Startet,
    Eingebettet,
    /// Läuft in eigenem Fenster: unter Linux, mit `einbetten = false` oder wenn Einbetten scheitert
    EigenesFenster,
    Beendet(Option<i32>),
    /// Start fehlgeschlagen
    Fehler,
}

struct Tab {
    app: AppEintrag,
    prozess: Option<Prozess>,
    fenster: Option<Hwnd>,
    zustand: Zustand,
    hinweis: String,
    /// Fenstertitel der App, etwa "Deal-App (3 ungelesen)"
    titel: String,
    platziert: Option<[i32; 4]>,
    fokus: bool,
    /// Update installiert, während die App lief: Neustart bringt die neue Version
    update_bereit: bool,
    /// Zeitpunkte der letzten Abstürze, für die Grenze der automatischen Neustarts
    abstuerze: Vec<Instant>,
    /// Geplanter Neustart nach einem Absturz
    neustart_um: Option<Instant>,
    /// Belegter Arbeitsspeicher, nur für die Startseite gelesen
    speicher: Option<u64>,
    /// Das Fenster der App reagiert nicht mehr
    haengt: bool,
}

impl Tab {
    fn neu(app: AppEintrag, prozess: Option<Prozess>, zustand: Zustand, hinweis: String, fokus: bool) -> Tab {
        Tab {
            app,
            prozess,
            fenster: None,
            zustand,
            hinweis,
            titel: String::new(),
            platziert: None,
            fokus,
            update_bereit: false,
            abstuerze: Vec::new(),
            speicher: None,
            haengt: false,
            neustart_um: None,
        }
    }

    fn anzeigename(&self) -> &str {
        if self.titel.trim().is_empty() {
            &self.app.name
        } else {
            &self.titel
        }
    }

    fn laeuft(&self) -> bool {
        matches!(self.zustand, Zustand::Wartet | Zustand::Startet | Zustand::Eingebettet | Zustand::EigenesFenster)
    }
}

enum Aktion {
    Aktivieren(Option<usize>),
    Oeffnen(Box<AppEintrag>),
    Schliessen(usize),
    NeuStarten(usize),
    /// Tab an eine andere Stelle ziehen
    Verschieben(usize, usize),
    /// Fenster der App aus dem Tab lösen, als eigenes Fenster
    Loesen(usize),
    /// Gelöstes Fenster zurück in den Tab
    Einbetten(usize),
}

pub struct Umgebung {
    einst: Einstellungen,
    entwurf: Einstellungen,
    ordner_text: String,
    konfig: PathBuf,
    ordner: PathBuf,
    katalog: Katalog,
    tabs: Vec<Tab>,
    aktiv: Option<usize>,
    seite: Seite,
    akzent: Color32,
    host: Option<Hwnd>,
    job: Option<Job>,
    befehle: Receiver<usize>,
    icons: HashMap<String, egui::TextureHandle>,
    schliessend: Vec<JoinHandle<()>>,
    /// Zuletzt geschlossene Tabs mit ihrer Stelle, für Strg+Umschalt+T
    geschlossen: Vec<(AppEintrag, usize)>,
    titel_zeit: Instant,
    fenstertitel: String,
    meldung: Option<(Instant, String)>,
    bilder: u64,
    // Updates
    stand: updates::Stand,
    upd: HashMap<String, updates::Zustand>,
    upd_tx: Sender<Meldung>,
    upd_rx: Receiver<Meldung>,
    pruefung_laeuft: bool,
    umgebung_neu: bool,
    token_text: String,
    github_offen: bool,
    github_eingabe: String,
    github_laeuft: bool,
    github_status: Option<(bool, String)>,
    /// App, die nach Rückfrage in den Papierkorb soll
    entfernen_frage: Option<AppEintrag>,
    /// Systemweites Tastenkürzel ist registriert
    kuerzel_an: bool,
    /// Zuletzt gesetzter Text am Symbol im Infobereich
    ib_text: String,
    // Hintergrund
    ctx: egui::Context,
    infobereich: Option<Infobereich>,
    ib_tx: Sender<infobereich::Ereignis>,
    ib_rx: Receiver<infobereich::Ereignis>,
    versteckt: bool,
    /// Wirklich beenden, nicht im Infobereich verstecken
    beenden: bool,
}

impl Umgebung {
    pub fn neu(cc: &eframe::CreationContext<'_>, befehle: Receiver<usize>, versteckt: bool) -> Umgebung {
        let konfig = einstellungen::konfig_ordner();
        let einst = Einstellungen::laden(&konfig);
        let ordner = einstellungen::app_ordner(&einst);
        einstellungen::ordner_anlegen(&ordner);
        // Reste früherer Updates: umbenannte alte exe und halbe Downloads
        updates::aufraeumen(&ordner);
        if let Some(dir) = crate::eigene_exe().parent() {
            updates::aufraeumen(dir);
        }
        let stand = updates::Stand::laden(&konfig);
        let katalog = katalog::einlesen(&ordner, Some(crate::eigene_exe()), &stand.verknuepft);
        let (upd_tx, upd_rx) = channel();
        let (ib_tx, ib_rx) = channel();
        let akzent = theme::accent(einst.akzent);
        theme::install_fonts(&cc.egui_ctx);
        theme::apply(&cc.egui_ctx, akzent);
        let mut u = Umgebung {
            token_text: einst.token().unwrap_or_default(),
            entwurf: einst.clone(),
            ordner_text: einst.app_ordner.as_ref().map(|p| p.display().to_string()).unwrap_or_default(),
            einst,
            konfig,
            ordner,
            katalog,
            tabs: Vec::new(),
            aktiv: None,
            seite: Seite::Apps,
            akzent,
            host: host_fenster(cc),
            job: Job::neu(),
            befehle,
            icons: HashMap::new(),
            schliessend: Vec::new(),
            geschlossen: Vec::new(),
            titel_zeit: Instant::now(),
            fenstertitel: String::new(),
            meldung: None,
            bilder: 0,
            stand,
            upd: HashMap::new(),
            upd_tx,
            upd_rx,
            pruefung_laeuft: false,
            umgebung_neu: false,
            github_offen: false,
            github_eingabe: String::new(),
            github_laeuft: false,
            github_status: None,
            entfernen_frage: None,
            kuerzel_an: false,
            ib_text: String::new(),
            ctx: cc.egui_ctx.clone(),
            infobereich: None,
            ib_tx,
            ib_rx,
            versteckt,
            beenden: false,
        };
        // Für einen zweiten Start: wohin er den Befehl zum Zeigen schickt
        if let Some(h) = u.host {
            let _ = std::fs::write(u.konfig.join("fenster.txt"), h.to_string());
        }
        u.infobereich_einrichten();
        u.autostart_abgleichen();
        u.kuerzel_abgleichen();
        protokoll!("App-Ordner {} · {} Apps · Fenster {:?} · Job {}", u.ordner.display(), u.katalog.apps.len(), u.host, u.job.is_some());
        for h in &u.katalog.hinweise {
            protokoll!("Nicht geladen: {h}");
        }
        // Erst Updates, dann die zuletzt offenen Apps: So starten sie gleich in der neuen Version
        let pruefen = u.einst.updates_beim_start;
        if u.einst.tabs_wiederherstellen {
            for id in u.einst.offene_tabs.clone() {
                if let Some(app) = u.katalog.apps.iter().find(|a| a.id == id).cloned() {
                    if pruefen {
                        u.tabs.push(Tab::neu(app, None, Zustand::Wartet, String::new(), false));
                    } else {
                        u.oeffnen(app, false);
                    }
                }
            }
            u.aktiv = u.einst.aktiver_tab.as_ref().and_then(|id| u.tabs.iter().position(|t| &t.app.id == id));
            if let Some(i) = u.aktiv {
                u.tabs[i].fokus = true;
            }
        }
        if pruefen {
            u.pruefung_starten(&cc.egui_ctx);
        }
        u
    }

    // ---------------------------------------------------------------- Updates

    /// Was sich aktualisieren lässt: die Umgebung selbst und jede App mit GitHub-Repo.
    /// Nur unter Windows, und nur Apps als .exe: Die Releases enthalten Windows-Programme.
    fn update_ziele(&self) -> Vec<Ziel> {
        let mut v = Vec::new();
        let selbst = cfg!(windows) && std::env::var_os("APP_UMGEBUNG_NACH_UPDATE").is_none();
        if let (true, Some(repo)) = (selbst, updates::repo_aus(env!("CARGO_PKG_REPOSITORY"))) {
            v.push(Ziel {
                id: UMGEBUNG.into(),
                exe: crate::eigene_exe().to_path_buf(),
                quelle: Quelle { repo, asset: Some(UMGEBUNG_EXE.into()) },
                installiert: self.stand.installiert.get(UMGEBUNG).cloned(),
            });
        }
        for app in &self.katalog.apps {
            let ist_exe = app.exe.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe"));
            if let (Some(q), true) = (&app.quelle, ist_exe) {
                v.push(Ziel { id: app.id.clone(), exe: app.exe.clone(), quelle: q.clone(), installiert: self.stand.installiert.get(&app.id).cloned() });
            }
        }
        v
    }

    /// Einmal beim Start: alle Ziele prüfen und Updates installieren
    fn pruefung_starten(&mut self, ctx: &egui::Context) {
        let ziele = self.update_ziele();
        protokoll!("Update-Prüfung · {} Ziele · Token {}", ziele.len(), self.einst.token().is_some());
        if ziele.is_empty() {
            self.pruefung_fertig(ctx);
            return;
        }
        self.pruefung_laeuft = true;
        let c = ctx.clone();
        updates::pruefen(ziele, self.einst.token(), self.upd_tx.clone(), move || c.request_repaint());
    }

    fn updates_verarbeiten(&mut self, ctx: &egui::Context) {
        while let Ok(m) = self.upd_rx.try_recv() {
            match m {
                Meldung::Ziel(id, z) => {
                    if let updates::Zustand::Installiert(tag) | updates::Zustand::Aktuell(tag) = &z {
                        if self.stand.installiert.get(&id) != Some(tag) {
                            self.stand.installiert.insert(id.clone(), tag.clone());
                            self.stand.speichern(&self.konfig);
                        }
                    }
                    if matches!(z, updates::Zustand::Installiert(_)) {
                        if id == UMGEBUNG {
                            self.umgebung_neu = true;
                        }
                        for t in &mut self.tabs {
                            if t.app.id == id && t.prozess.is_some() && t.laeuft() {
                                t.update_bereit = true;
                            }
                        }
                    }
                    self.upd.insert(id, z);
                }
                Meldung::Notiz(id, tag, notiz) => {
                    self.stand.neuigkeit(&id, &tag, &notiz);
                    self.stand.speichern(&self.konfig);
                }
                Meldung::Fertig => {
                    self.pruefung_laeuft = false;
                    self.pruefung_fertig(ctx);
                }
                Meldung::Hinzugefuegt(Ok((id, quelle, tag))) => {
                    self.github_laeuft = false;
                    self.stand.verknuepft.insert(id.clone(), quelle);
                    self.stand.installiert.insert(id.clone(), tag.clone());
                    self.stand.speichern(&self.konfig);
                    self.neu_einlesen();
                    let name = self.katalog.apps.iter().find(|a| a.id == id).map(|a| a.name.clone()).unwrap_or(id.clone());
                    self.upd.insert(id, updates::Zustand::Aktuell(tag.clone()));
                    self.github_status = Some((true, format!("{name} installiert · {}", build_text(&tag))));
                    self.github_eingabe.clear();
                }
                Meldung::Hinzugefuegt(Err(e)) => {
                    self.github_laeuft = false;
                    self.github_status = Some((false, e));
                }
            }
        }
    }

    /// Prüfung fertig: Hat sich die Umgebung erneuert, startet sie neu. Sonst starten die wartenden Apps.
    fn pruefung_fertig(&mut self, ctx: &egui::Context) {
        if self.umgebung_neu {
            protokoll!("Umgebung aktualisiert · starte neu");
            crate::NEUSTART.store(true, std::sync::atomic::Ordering::SeqCst);
            self.beenden = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if self.upd.values().any(|z| matches!(z, updates::Zustand::Installiert(_))) {
            self.neu_einlesen();
        }
        for i in 0..self.tabs.len() {
            if self.tabs[i].zustand == Zustand::Wartet {
                self.neu_starten(i);
                self.tabs[i].fokus = self.aktiv == Some(i);
            }
        }
    }

    /// App-Ordner neu lesen und die Einträge offener Tabs auffrischen
    fn neu_einlesen(&mut self) {
        self.katalog = katalog::einlesen(&self.ordner, Some(crate::eigene_exe()), &self.stand.verknuepft);
        self.icons.clear();
        for t in &mut self.tabs {
            if let Some(a) = self.katalog.apps.iter().find(|a| a.id == t.app.id) {
                t.app = a.clone();
            }
        }
    }

    /// Auf die Startseite gezogene exe in den App-Ordner kopieren und gleich einlesen
    fn dateien_ablegen(&mut self, ctx: &egui::Context) {
        let (schwebend, abgelegt) = ctx.input(|i| (!i.raw.hovered_files.is_empty(), i.raw.dropped_files.clone()));
        if schwebend {
            let flaeche = ctx.content_rect();
            let maler = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("ablegen")));
            maler.rect_filled(flaeche, 0.0, Color32::from_black_alpha(200));
            maler.rect_stroke(flaeche.shrink(12.0), theme::RADIUS, Stroke::new(1.0, self.akzent), egui::StrokeKind::Inside);
            maler.text(flaeche.center(), egui::Align2::CENTER_CENTER, "exe hier ablegen, um sie als App hinzuzufügen", egui::FontId::proportional(18.0), theme::TEXT);
        }
        if abgelegt.is_empty() {
            return;
        }
        einstellungen::ordner_anlegen(&self.ordner);
        let mut neu = Vec::new();
        let mut fehler = Vec::new();
        for d in abgelegt {
            let pfad = d.path().to_path_buf();
            let name = pfad.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            if !name.to_lowercase().ends_with(".exe") {
                fehler.push(format!("{name}: keine exe"));
                continue;
            }
            let ziel = self.ordner.join(&name);
            if ziel.exists() {
                fehler.push(format!("{name} liegt schon im Ordner"));
            } else if let Err(e) = std::fs::copy(&pfad, &ziel) {
                fehler.push(format!("{name}: {e}"));
            } else {
                protokoll!("{name} in den App-Ordner kopiert");
                neu.push(name);
            }
        }
        if !neu.is_empty() {
            self.neu_einlesen();
        }
        let text = [if neu.is_empty() { String::new() } else { format!("Hinzugefügt · {}", neu.join(", ")) }, fehler.join(" · ")]
            .into_iter()
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
        self.meldung = Some((Instant::now(), text));
    }

    fn github_hinzufuegen(&mut self, ctx: &egui::Context) {
        self.github_laeuft = true;
        self.github_status = None;
        let vorhandene = self.katalog.apps.iter().map(|a| a.exe.clone()).collect();
        let c = ctx.clone();
        updates::hinzufuegen(self.github_eingabe.trim().to_string(), self.ordner.clone(), vorhandene, self.einst.token(), self.upd_tx.clone(), move || {
            c.request_repaint()
        });
    }

    /// Kurzer Text zum Update-Stand eines Ziels, für Kachel und Einstellungen
    fn update_text(&self, id: &str, lang: bool) -> Option<(String, Color32)> {
        let z = self.upd.get(id)?;
        Some(match z {
            updates::Zustand::Pruefe => ("Sucht Update".into(), theme::TEXT_MUTED),
            updates::Zustand::Aktuell(t) => (if lang { format!("{} · aktuell", build_text(t)) } else { build_text(t) }, theme::TEXT_MUTED),
            updates::Zustand::Laedt(t) => (format!("Lädt {}", build_text(t)), theme::BLUE),
            updates::Zustand::Installiert(t) => (if lang { format!("{} installiert", build_text(t)) } else { format!("{} neu", build_text(t)) }, theme::PROGRESS),
            updates::Zustand::Fehler(e) => (if lang { e.clone() } else { "Update-Fehler".into() }, theme::YELLOW),
        })
    }

    fn akzent_rgb(&self) -> [u8; 3] {
        [self.akzent.r(), self.akzent.g(), self.akzent.b()]
    }

    fn starten(&self, app: &AppEintrag) -> Result<Prozess, String> {
        let start = Start { host: self.host.filter(|_| fenster::EINBETTEN), akzent: self.akzent_rgb(), job: self.job.as_ref() };
        let p = Prozess::starten(app, &start).map_err(|e| e.to_string());
        match &p {
            Ok(p) => protokoll!("{} gestartet · PID {}", app.name, p.pid),
            Err(e) => protokoll!("{} startet nicht: {e}", app.name),
        }
        p
    }

    /// Öffnet eine App als Tab. Ist sie schon offen, wird nur ihr Tab gewählt.
    fn oeffnen(&mut self, app: AppEintrag, aktivieren: bool) {
        if let Some(i) = self.tabs.iter().position(|t| t.app.id == app.id) {
            if !self.tabs[i].laeuft() {
                self.neu_starten(i);
            }
            if aktivieren {
                self.aktivieren(Some(i));
            }
            return;
        }
        let (prozess, zustand, hinweis) = match self.starten(&app) {
            Ok(p) => (Some(p), Zustand::Startet, String::new()),
            Err(e) => (None, Zustand::Fehler, e),
        };
        self.tabs.push(Tab::neu(app, prozess, zustand, hinweis, aktivieren));
        if aktivieren {
            self.aktiv = Some(self.tabs.len() - 1);
        }
    }

    // ---------------------------------------------------------------- Hintergrund

    /// Symbol im Infobereich an- oder abschalten, je nach Einstellung
    fn infobereich_einrichten(&mut self) {
        if self.einst.infobereich && self.infobereich.is_none() {
            match Infobereich::neu(self.ib_tx.clone(), self.ctx.clone()) {
                Ok(i) => {
                    self.infobereich = Some(i);
                    self.ib_text.clear();
                }
                Err(e) => protokoll!("Infobereich nicht verfügbar: {e}"),
            }
        } else if !self.einst.infobereich {
            self.infobereich = None;
        }
    }

    /// Am Symbol im Infobereich stehen die Titel der Apps, etwa "Deal-App · 3 ungelesen"
    fn infobereich_text(&mut self) {
        let Some(ib) = &self.infobereich else { return };
        let mut text = String::from("App-Umgebung");
        for t in &self.tabs {
            if !t.titel.is_empty() && t.titel != t.app.name {
                text.push('\n');
                text.push_str(&t.titel);
            }
        }
        if text != self.ib_text {
            ib.hinweis(&text);
            self.ib_text = text;
        }
    }

    /// Systemweites Tastenkürzel an die Einstellung anpassen
    fn kuerzel_abgleichen(&mut self) {
        let Some(h) = self.host else { return };
        if self.kuerzel_an == self.einst.kuerzel {
            return;
        }
        if fenster::kuerzel_setzen(h, self.einst.kuerzel) {
            self.kuerzel_an = self.einst.kuerzel;
            protokoll!("Tastenkürzel Strg+Alt+Leertaste {}", if self.kuerzel_an { "an" } else { "aus" });
        } else {
            protokoll!("Tastenkürzel Strg+Alt+Leertaste ist von einem anderen Programm belegt");
            self.meldung = Some((Instant::now(), "Strg+Alt+Leertaste ist schon von einem anderen Programm belegt".into()));
            self.einst.kuerzel = false;
            self.entwurf.kuerzel = false;
        }
    }

    /// Eintrag für den Start mit Windows an die Einstellung und den Ort der exe anpassen
    fn autostart_abgleichen(&mut self) {
        let befehl = format!("\"{}\" {}", crate::eigene_exe().display(), crate::AUTOSTART_ARG);
        let ist = fenster::autostart_befehl();
        let soll = self.einst.mit_windows_starten.then_some(befehl.clone());
        if ist == soll || (!cfg!(windows) && !self.einst.mit_windows_starten) {
            return;
        }
        match fenster::autostart_setzen(self.einst.mit_windows_starten, &befehl) {
            Ok(()) => protokoll!("Start mit Windows {}", if self.einst.mit_windows_starten { "eingetragen" } else { "entfernt" }),
            Err(e) => {
                protokoll!("Start mit Windows: {e}");
                self.meldung = Some((Instant::now(), e));
            }
        }
    }

    fn zeigen(&mut self) {
        self.versteckt = false;
        self.ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        self.ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        self.ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        if let Some(i) = self.aktiv {
            self.tabs[i].fokus = true;
        }
    }

    fn verstecken(&mut self) {
        protokoll!("Versteckt im Infobereich");
        self.versteckt = true;
        self.ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
    }

    fn beenden_jetzt(&mut self) {
        self.beenden = true;
        self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    /// Abgestürzte Apps nach einer Pause neu starten
    fn neustarts_ausfuehren(&mut self) {
        let jetzt = Instant::now();
        for i in 0..self.tabs.len() {
            if self.tabs[i].neustart_um.is_some_and(|t| t <= jetzt) {
                self.tabs[i].neustart_um = None;
                protokoll!("{} wird nach Absturz neu gestartet", self.tabs[i].app.name);
                let fokus = self.aktiv == Some(i);
                let abstuerze = std::mem::take(&mut self.tabs[i].abstuerze);
                self.neu_starten(i);
                self.tabs[i].abstuerze = abstuerze;
                self.tabs[i].fokus = fokus;
            }
        }
    }

    fn aktivieren(&mut self, ziel: Option<usize>) {
        self.aktiv = ziel.filter(|i| *i < self.tabs.len());
        if let Some(i) = self.aktiv {
            self.tabs[i].fokus = true;
        }
    }

    fn neu_starten(&mut self, i: usize) {
        let tab = &mut self.tabs[i];
        if let Some(p) = tab.prozess.take() {
            self.schliessend.push(p.schliessen(tab.fenster.take(), SCHLIESS_FRIST));
        }
        let app = tab.app.clone();
        let ergebnis = self.starten(&app);
        let tab = &mut self.tabs[i];
        tab.titel.clear();
        tab.platziert = None;
        tab.fenster = None;
        tab.fokus = true;
        tab.update_bereit = false;
        tab.neustart_um = None;
        match ergebnis {
            Ok(p) => {
                tab.prozess = Some(p);
                tab.zustand = Zustand::Startet;
                tab.hinweis.clear();
            }
            Err(e) => {
                tab.zustand = Zustand::Fehler;
                tab.hinweis = e;
            }
        }
    }

    fn schliessen(&mut self, i: usize) {
        let tab = self.tabs.remove(i);
        protokoll!("{} wird geschlossen", tab.app.name);
        self.geschlossen.push((tab.app.clone(), i));
        if self.geschlossen.len() > 10 {
            self.geschlossen.remove(0);
        }
        if let Some(p) = tab.prozess {
            self.schliessend.push(p.schliessen(tab.fenster, SCHLIESS_FRIST));
        }
        self.aktiv = match self.aktiv {
            Some(a) if a == i && i < self.tabs.len() => Some(i),
            Some(a) if a == i => self.tabs.len().checked_sub(1),
            Some(a) if a > i => Some(a - 1),
            a => a,
        };
        if let Some(a) = self.aktiv {
            self.tabs[a].fokus = true;
        }
    }

    fn befehl(&mut self, b: usize) {
        protokoll!("Befehl {b}");
        let n = self.tabs.len();
        // Reihenfolge wie in der Leiste: Start, dann die Tabs
        let pos = self.aktiv.map_or(0, |i| i + 1);
        match b {
            befehl::NAECHSTER_TAB => {
                let ziel = (pos + 1) % (n + 1);
                self.aktivieren(ziel.checked_sub(1));
            }
            befehl::VORHERIGER_TAB => {
                let ziel = (pos + n) % (n + 1);
                self.aktivieren(ziel.checked_sub(1));
            }
            befehl::START => self.aktiv = None,
            befehl::TAB_SCHLIESSEN => {
                if let Some(i) = self.aktiv {
                    self.schliessen(i);
                }
            }
            befehl::WIEDER_OEFFNEN => self.wieder_oeffnen(),
            ZEIGEN => self.zeigen(),
            LOESEN => {
                if let Some(i) = self.aktiv {
                    self.loesen(i);
                }
            }
            EINBETTEN => {
                if let Some(i) = self.aktiv {
                    self.zurueck_einbetten(i);
                }
            }
            UMSCHALTEN => {
                let vorn = !self.versteckt && self.host.is_some_and(fenster::im_vordergrund);
                if !vorn {
                    self.zeigen();
                } else if self.infobereich.is_some() {
                    self.verstecken();
                } else {
                    self.ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                }
            }
            BEENDEN => self.beenden_jetzt(),
            x if (befehl::TAB + 1..=befehl::TAB + 9).contains(&x) && n > 0 => {
                let k = x - befehl::TAB;
                self.aktivieren(Some(if k == 9 { n - 1 } else { (k - 1).min(n - 1) }));
            }
            _ => {}
        }
    }

    /// Fenster der App aus dem Tab lösen: eigenes Fenster mit Rahmen, etwa für einen zweiten Bildschirm
    fn loesen(&mut self, i: usize) {
        let tab = &mut self.tabs[i];
        let (Zustand::Eingebettet, Some(f)) = (tab.zustand, tab.fenster) else { return };
        if fenster::loesen(f) {
            protokoll!("{} aus dem Tab gelöst", tab.app.name);
            tab.zustand = Zustand::EigenesFenster;
            tab.hinweis = "Aus dem Tab gelöst".into();
            tab.platziert = None;
        }
    }

    /// Gelöstes Fenster wieder als Tab einbetten
    fn zurueck_einbetten(&mut self, i: usize) {
        let (Some(host), tab) = (self.host, &mut self.tabs[i]) else { return };
        let (Zustand::EigenesFenster, Some(f)) = (tab.zustand, tab.fenster) else { return };
        if fenster::einbetten(host, f) {
            protokoll!("{} wieder im Tab", tab.app.name);
            tab.zustand = Zustand::Eingebettet;
            tab.hinweis.clear();
            tab.platziert = None;
            tab.fokus = true;
        }
    }

    /// Zuletzt geschlossenen Tab an seiner alten Stelle wieder öffnen
    fn wieder_oeffnen(&mut self) {
        while let Some((app, stelle)) = self.geschlossen.pop() {
            // Inzwischen entfernt oder schon wieder offen: den nächsten nehmen
            if !self.katalog.apps.iter().any(|a| a.id == app.id) || self.tabs.iter().any(|t| t.app.id == app.id) {
                continue;
            }
            self.oeffnen(app, true);
            let neu = self.tabs.len() - 1;
            let ziel = stelle.min(neu);
            let tab = self.tabs.remove(neu);
            self.tabs.insert(ziel, tab);
            self.aktiv = Some(ziel);
            return;
        }
    }

    fn tastatur(&mut self, ctx: &egui::Context) {
        let befehle = ctx.input(|i| {
            let mut v = Vec::new();
            if i.modifiers.command && !i.modifiers.alt {
                if i.key_pressed(Key::Tab) {
                    v.push(if i.modifiers.shift { befehl::VORHERIGER_TAB } else { befehl::NAECHSTER_TAB });
                }
                if i.key_pressed(Key::T) {
                    v.push(if i.modifiers.shift { befehl::WIEDER_OEFFNEN } else { befehl::START });
                }
                if i.key_pressed(Key::W) {
                    v.push(befehl::TAB_SCHLIESSEN);
                }
                let zahlen = [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9];
                for (n, k) in zahlen.iter().enumerate() {
                    if i.key_pressed(*k) {
                        v.push(befehl::TAB + n + 1);
                    }
                }
            }
            v
        });
        for b in befehle {
            self.befehl(b);
        }
    }

    /// Prozesse prüfen, Fenster suchen und einbetten, Titel lesen
    fn aktualisieren(&mut self) {
        self.schliessend.retain(|h| !h.is_finished());
        let titel_lesen = self.titel_zeit.elapsed() > Duration::from_secs(1);
        if titel_lesen {
            self.titel_zeit = Instant::now();
        }
        let host = self.host.filter(|_| fenster::EINBETTEN);
        let startseite = self.aktiv.is_none() && !self.versteckt;
        let neu_starten = self.einst.abstuerze_neu_starten;
        for tab in &mut self.tabs {
            let Some(p) = &mut tab.prozess else { continue };
            if let Some(code) = p.beendet() {
                if tab.zustand != Zustand::Beendet(code) {
                    protokoll!("{} beendet · Code {code:?}", tab.app.name);
                    tab.zustand = Zustand::Beendet(code);
                    tab.fenster = None;
                    tab.titel.clear();
                    // Absturz: nach einer Pause neu starten, aber nicht endlos
                    if code != Some(0) && neu_starten {
                        let jetzt = Instant::now();
                        tab.abstuerze.retain(|t| jetzt.duration_since(*t) < ABSTURZ_FENSTER);
                        tab.abstuerze.push(jetzt);
                        if tab.abstuerze.len() <= ABSTURZ_MAX {
                            tab.neustart_um = Some(jetzt + ABSTURZ_PAUSE);
                        } else {
                            tab.hinweis = format!("{ABSTURZ_MAX}-mal abgestürzt in zehn Minuten · kein automatischer Neustart mehr");
                        }
                    }
                }
                continue;
            }
            if tab.zustand == Zustand::Eingebettet && !tab.fenster.is_some_and(fenster::existiert) {
                // Die App hat ihr Fenster neu erzeugt: erneut suchen
                tab.zustand = Zustand::Startet;
                tab.fenster = None;
            }
            if tab.zustand == Zustand::Startet {
                match host {
                    Some(h) if tab.app.einbetten => {
                        if let Some(f) = fenster::fenster_suchen(p.pid) {
                            protokoll!("Fenster von {} gefunden · {f:#x} · bette ein", tab.app.name);
                            if fenster::einbetten(h, f) {
                                protokoll!("{} eingebettet", tab.app.name);
                                tab.fenster = Some(f);
                                tab.zustand = Zustand::Eingebettet;
                                tab.platziert = None;
                            } else {
                                protokoll!("Einbetten von {} fehlgeschlagen", tab.app.name);
                                tab.zustand = Zustand::EigenesFenster;
                                tab.hinweis = "Einbetten fehlgeschlagen".into();
                            }
                        }
                    }
                    _ => tab.zustand = Zustand::EigenesFenster,
                }
            }
            if titel_lesen {
                if let Some(f) = tab.fenster {
                    tab.titel = fenster::titel(f);
                }
                if startseite {
                    tab.speicher = p.speicher();
                }
                let haengt = tab.fenster.is_some_and(fenster::haengt);
                if haengt != tab.haengt {
                    protokoll!("{} {}", tab.app.name, if haengt { "reagiert nicht" } else { "reagiert wieder" });
                    tab.haengt = haengt;
                }
            }
        }
    }

    /// Setzt das aktive App-Fenster auf die Inhaltsfläche, alle anderen daneben außer Sicht.
    /// Außer Sicht statt versteckt, damit die Apps im Hintergrund weiterlaufen.
    fn fenster_platzieren(&mut self, ctx: &egui::Context, inhalt: Option<Rect>) {
        let Some(host) = self.host.filter(|_| fenster::EINBETTEN) else { return };
        let ppp = ctx.pixels_per_point();
        let px = |r: Rect| {
            [(r.min.x * ppp).round() as i32, (r.min.y * ppp).round() as i32, (r.width() * ppp).round() as i32, (r.height() * ppp).round() as i32]
        };
        let ziel_aktiv = inhalt.map(px);
        let host_eingabe = ctx.memory(|m| m.focused().is_some());
        for (i, tab) in self.tabs.iter_mut().enumerate() {
            let (Zustand::Eingebettet, Some(f)) = (tab.zustand, tab.fenster) else { continue };
            if !fenster::ist_eingebettet(host, f) {
                protokoll!("{} hing nicht mehr in der Umgebung · bette neu ein", tab.app.name);
                fenster::einbetten(host, f);
                tab.platziert = None;
            }
            let aktiv = Some(i) == self.aktiv;
            let ziel = match (aktiv, ziel_aktiv) {
                (true, Some(r)) => r,
                _ => {
                    let b = tab.platziert.or(ziel_aktiv).unwrap_or([0, LEISTE as i32, 1200, 800]);
                    if b[0] < 0 {
                        b
                    } else {
                        [-(b[2] + 200), b[1], b[2], b[3]]
                    }
                }
            };
            if tab.platziert != Some(ziel) {
                let sichtbar = ziel[0] >= 0;
                let wechsel = tab.platziert.map(|p| p[0] >= 0) != Some(sichtbar);
                if wechsel {
                    protokoll!("{} {} · {ziel:?}", tab.app.name, if sichtbar { "sichtbar" } else { "außer Sicht" });
                }
                fenster::platzieren(f, ziel);
                tab.platziert = Some(ziel);
            }
            if aktiv {
                if tab.fokus {
                    fenster::fokus_setzen(f);
                    tab.fokus = false;
                } else if !host_eingabe {
                    fenster::fokus_weitergeben(host, f);
                }
            }
        }
    }

    fn icon(&mut self, ctx: &egui::Context, app: &AppEintrag) -> Option<egui::TextureHandle> {
        if let Some(t) = self.icons.get(&app.id) {
            return Some(t.clone());
        }
        let b = app.icon.as_ref()?;
        let img = egui::ColorImage::from_rgba_unmultiplied([b.breite, b.hoehe], &b.rgba);
        let t = ctx.load_texture(format!("icon-{}", app.id), img, egui::TextureOptions::LINEAR);
        self.icons.insert(app.id.clone(), t.clone());
        Some(t)
    }

    fn ausfuehren(&mut self, a: Aktion) {
        match a {
            Aktion::Aktivieren(z) => {
                self.aktivieren(z);
                // Klick auf den Tab einer gelösten App holt auch ihr Fenster nach vorn
                if let Some((Zustand::EigenesFenster, Some(f))) = self.aktiv.map(|i| (self.tabs[i].zustand, self.tabs[i].fenster)) {
                    fenster::nach_vorn(f);
                }
            }
            Aktion::Loesen(i) => self.loesen(i),
            Aktion::Einbetten(i) => self.zurueck_einbetten(i),
            Aktion::Verschieben(von, nach) => {
                self.tabs.swap(von, nach);
                self.aktiv = match self.aktiv {
                    Some(a) if a == von => Some(nach),
                    Some(a) if a == nach => Some(von),
                    a => a,
                };
            }
            Aktion::Oeffnen(app) => self.oeffnen(*app, true),
            Aktion::Schliessen(i) => self.schliessen(i),
            Aktion::NeuStarten(i) => self.neu_starten(i),
        }
    }

    // ---------------------------------------------------------------- Tab-Leiste

    fn tab_leiste(&mut self, ui: &mut egui::Ui) -> Option<Aktion> {
        let mut aktion = None;
        let ctx = ui.ctx().clone();
        let rect = ui.max_rect();
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        let update_bereit = self.aktiv.is_some_and(|i| self.tabs[i].update_bereit);
        let loesbar = self.aktiv.is_some_and(|i| self.tabs[i].zustand == Zustand::Eingebettet);
        let rechts = if loesbar { 80.0 } else { 0.0 }
            + match (self.aktiv.is_some(), update_bereit) {
                (true, true) => 180.0,
                (true, false) => 110.0,
                _ => 0.0,
        };
        let n = self.tabs.len().max(1) as f32;
        let breite = ((rect.width() - START_BREITE - rechts) / n).clamp(110.0, 230.0);
        ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, theme::BORDER));
        let mut gezogen: Option<(usize, Rect)> = None;
        let mut rechtecke: Vec<Rect> = Vec::new();
        ui.horizontal(|ui| {
            let start = TabAnsicht { text: "Start", icon: None, monogramm: None, aktiv: self.aktiv.is_none(), schliessbar: false, laedt: false, gedimmt: false, warnung: false };
            if tab_zeichnen(ui, egui::Id::unique("tab-start"), START_BREITE, start, self.akzent).0.clicked() {
                aktion = Some(Aktion::Aktivieren(None));
            }
            for i in 0..self.tabs.len() {
                let app = self.tabs[i].app.clone();
                let icon = self.icon(&ctx, &app);
                let tab = &self.tabs[i];
                let text = if tab.haengt { format!("{} · reagiert nicht", tab.app.name) } else { tab.anzeigename().to_string() };
                let ansicht = TabAnsicht {
                    text: &text,
                    warnung: tab.haengt,
                    icon: icon.as_ref(),
                    monogramm: app.name.chars().next(),
                    aktiv: self.aktiv == Some(i),
                    schliessbar: true,
                    laedt: matches!(tab.zustand, Zustand::Startet | Zustand::Wartet),
                    gedimmt: !tab.laeuft(),
                };
                let (resp, schliessen) = tab_zeichnen(ui, egui::Id::unique(("tab", &app.id)), breite, ansicht, self.akzent);
                if schliessen || resp.middle_clicked() {
                    aktion = Some(Aktion::Schliessen(i));
                } else if resp.clicked() {
                    aktion = Some(Aktion::Aktivieren(Some(i)));
                } else if resp.dragged() {
                    gezogen = Some((i, resp.rect));
                }
                rechtecke.push(resp.rect);
            }
        });
        // Gezogener Tab tauscht mit dem Nachbarn, sobald der Zeiger dessen Mitte überquert
        if let (Some((i, _)), Some(zeiger)) = (gezogen, ui.ctx().pointer_interact_pos()) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            if i > 0 && zeiger.x < rechtecke[i - 1].center().x {
                aktion = Some(Aktion::Verschieben(i, i - 1));
            } else if i + 1 < rechtecke.len() && zeiger.x > rechtecke[i + 1].center().x {
                aktion = Some(Aktion::Verschieben(i, i + 1));
            }
        }
        // Aktionen rechts. Keine Menüs oder Tooltips: Sie lägen unter dem Fenster der App.
        if let Some(i) = self.aktiv {
            let mut links = rect.right() - rechts;
            if loesbar {
                let r = Rect::from_min_max(pos2(links, rect.top()), pos2(links + 80.0, rect.bottom()));
                if leisten_knopf(ui, r.shrink2(vec2(10.0, 5.0)), "Lösen", self.akzent, None).clicked() {
                    aktion = Some(Aktion::Loesen(i));
                }
                links += 80.0;
            }
            let r = Rect::from_min_max(pos2(links, rect.top()), rect.right_bottom());
            let (text, farbe) = if update_bereit { ("Update · Neu starten", Some(theme::BLUE)) } else { ("Neu starten", None) };
            if leisten_knopf(ui, r.shrink2(vec2(10.0, 5.0)), text, self.akzent, farbe).clicked() {
                aktion = Some(Aktion::NeuStarten(i));
            }
        }
        aktion
    }

    // ---------------------------------------------------------------- Startseite

    fn seitenleiste(&mut self, ui: &mut egui::Ui) {
        ui.add_space(18.0);
        ui.horizontal(|ui| {
            ui.add_space(6.0);
            ui.label(RichText::new("App-Umgebung").size(17.0).strong().color(self.akzent));
        });
        let offen = self.tabs.iter().filter(|t| t.laeuft()).count();
        ui.horizontal(|ui| {
            ui.add_space(6.0);
            ui.label(RichText::new(format!("{} Apps · {} offen", self.katalog.apps.len(), offen)).small().color(theme::TEXT_MUTED));
        });
        ui.add_space(14.0);
        ui.spacing_mut().item_spacing.y = 4.0;
        for (s, name) in [(Seite::Apps, "Apps"), (Seite::Einstellungen, "Einstellungen")] {
            if theme::nav_item(ui, self.seite == s, name, self.akzent).clicked() {
                self.seite = s;
            }
        }
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            ui.add_space(12.0);
            ui.horizontal_wrapped(|ui| {
                ui.add_space(6.0);
                ui.label(RichText::new(kurzer_pfad(&self.ordner, 30)).small().color(theme::TEXT_MUTED))
                    .on_hover_text(self.ordner.display().to_string());
            });
            ui.horizontal(|ui| {
                ui.add_space(6.0);
                ui.label(RichText::new("App-Ordner").small().color(theme::TEXT_SOFT));
            });
            ui.add_space(8.0);
            let stand = if self.pruefung_laeuft {
                Some(("Sucht Updates".to_string(), theme::BLUE, None))
            } else if self.umgebung_neu {
                Some(("Startet neu".to_string(), theme::BLUE, None))
            } else {
                match self.upd.get(UMGEBUNG) {
                    Some(updates::Zustand::Aktuell(t)) => Some((format!("{} · aktuell", build_text(t)), theme::TEXT_MUTED, None)),
                    Some(updates::Zustand::Fehler(e)) => Some(("Update-Prüfung fehlgeschlagen".to_string(), theme::YELLOW, Some(e.clone()))),
                    _ => None,
                }
            };
            if let Some((text, farbe, hover)) = stand {
                ui.horizontal(|ui| {
                    ui.add_space(6.0);
                    if self.pruefung_laeuft || self.umgebung_neu {
                        ui.add(egui::Spinner::new().size(11.0).color(farbe));
                    }
                    let r = ui.label(RichText::new(text).small().color(farbe));
                    if let Some(h) = hover {
                        r.on_hover_text(h);
                    }
                });
            }
        });
    }

    fn apps_seite(&mut self, ui: &mut egui::Ui) -> Option<Aktion> {
        let mut aktion = None;
        theme::page_title(ui, "Apps", self.akzent);
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let w = ((ui.available_width() - 3.0 * ui.spacing().item_spacing.x) / 4.0).clamp(140.0, 260.0);
            if theme::wide_button(ui, "Ordner öffnen", w).clicked() {
                einstellungen::ordner_anlegen(&self.ordner);
                fenster::ordner_oeffnen(&self.ordner);
            }
            if theme::wide_button(ui, "Neu einlesen", w).clicked() {
                self.neu_einlesen();
                self.meldung = Some((Instant::now(), format!("{} Apps gefunden", self.katalog.apps.len())));
            }
            if theme::wide_button(ui, "Von GitHub hinzufügen", w).clicked() {
                self.github_offen = !self.github_offen;
                self.github_status = None;
            }
            if let Some((t, m)) = &self.meldung {
                if t.elapsed() < Duration::from_secs(4) {
                    ui.add_space(8.0);
                    ui.label(RichText::new(m).color(theme::TEXT_MUTED));
                }
            }
        });
        if self.github_offen {
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let r = ui.add(egui::TextEdit::singleline(&mut self.github_eingabe).hint_text("besitzer/repo oder GitHub-Link").desired_width(360.0));
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                if self.github_laeuft {
                    ui.add(egui::Spinner::new().size(16.0).color(theme::BLUE));
                    ui.label(RichText::new("Lädt aus dem neuesten Release").color(theme::TEXT_MUTED));
                } else if (theme::action_button(ui, "Installieren", self.akzent).clicked() || enter) && !self.github_eingabe.trim().is_empty() {
                    self.github_hinzufuegen(ui.ctx());
                }
                if let Some((ok, text)) = &self.github_status {
                    ui.label(RichText::new(text).color(if *ok { theme::PROGRESS } else { theme::YELLOW }));
                }
            });
            ui.label(
                RichText::new("Lädt die exe aus dem neuesten Release in den App-Ordner. Liegt die App schon dort, wird sie ersetzt und bekommt ab jetzt Updates.")
                    .small()
                    .color(theme::TEXT_MUTED),
            );
        }
        if let Some(app) = self.entfernen_frage.clone() {
            ui.add_space(14.0);
            let laeuft = self.tabs.iter().any(|t| t.app.id == app.id && t.prozess.is_some() && t.laeuft());
            egui::Frame::new().fill(theme::CARD).stroke(Stroke::new(1.0, theme::RED)).corner_radius(theme::RADIUS).inner_margin(12).show(ui, |ui| {
                ui.set_width(ui.available_width());
                let ziel = if app.id.contains('/') { app.exe.parent().map(|p| p.to_path_buf()) } else { Some(app.exe.clone()) };
                ui.horizontal(|ui| {
                    if laeuft {
                        ui.label(RichText::new(format!("{} läuft noch · erst den Tab schließen", app.name)).color(theme::YELLOW));
                    } else {
                        ui.label(format!("{} in den Papierkorb legen?", app.name));
                        if let Some(z) = &ziel {
                            ui.label(RichText::new(z.display().to_string()).small().color(theme::TEXT_MUTED));
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Abbrechen").clicked() {
                            self.entfernen_frage = None;
                        }
                        if !laeuft && theme::action_button(ui, "Entfernen", theme::RED).clicked() {
                            self.entfernen_frage = None;
                            let ergebnis = ziel.ok_or_else(|| "Kein Pfad".to_string()).and_then(|z| fenster::papierkorb(&z));
                            match ergebnis {
                                Ok(()) => {
                                    protokoll!("{} in den Papierkorb gelegt", app.name);
                                    self.tabs.retain(|t| t.app.id != app.id);
                                    self.aktiv = None;
                                    self.stand.verknuepft.remove(&app.id);
                                    self.stand.installiert.remove(&app.id);
                                    self.stand.neu.retain(|n| n.id != app.id);
                                    self.stand.speichern(&self.konfig);
                                    self.neu_einlesen();
                                    self.meldung = Some((Instant::now(), format!("{} entfernt · im Papierkorb", app.name)));
                                }
                                Err(e) => self.meldung = Some((Instant::now(), e)),
                            }
                        }
                    });
                });
            });
        }
        if !self.stand.neu.is_empty() {
            ui.add_space(14.0);
            let mut weg = false;
            egui::Frame::new().fill(theme::CARD).stroke(Stroke::new(1.0, theme::BORDER)).corner_radius(theme::RADIUS).inner_margin(12).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    theme::section_title(ui, "Neu", self.akzent);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        weg = ui.button("Gelesen").clicked();
                    });
                });
                for n in &self.stand.neu {
                    let name = if n.id == UMGEBUNG {
                        "App-Umgebung".to_string()
                    } else {
                        self.katalog.apps.iter().find(|a| a.id == n.id).map(|a| a.name.clone()).unwrap_or(n.id.clone())
                    };
                    let repo = if n.id == UMGEBUNG {
                        updates::repo_aus(env!("CARGO_PKG_REPOSITORY"))
                    } else {
                        self.katalog.apps.iter().find(|a| a.id == n.id).and_then(|a| a.quelle.as_ref().map(|q| q.repo.clone()))
                    };
                    let erste = n.notiz.lines().next().unwrap_or("").trim();
                    ui.horizontal_wrapped(|ui| {
                        let kopf = format!("{name} · {}", build_text(&n.tag));
                        // Mit Repo führt der Name zum Release auf GitHub
                        match &repo {
                            Some(r) => {
                                ui.hyperlink_to(RichText::new(kopf).color(theme::TEXT), format!("https://github.com/{r}/releases/tag/{}", n.tag));
                            }
                            None => {
                                ui.label(RichText::new(kopf).color(theme::TEXT));
                            }
                        }
                        if !erste.is_empty() {
                            let r = ui.label(RichText::new(erste).color(theme::TEXT_MUTED));
                            if n.notiz.lines().count() > 1 {
                                r.on_hover_text(&n.notiz);
                            }
                        }
                    });
                }
            });
            if weg {
                self.stand.neu.clear();
                self.stand.speichern(&self.konfig);
            }
        }
        ui.add_space(16.0);
        if self.katalog.apps.is_empty() {
            ui.label(RichText::new("Keine Apps gefunden").size(15.0).color(theme::TEXT));
            ui.add_space(4.0);
            ui.label(RichText::new("Eine .exe oder einen Ordner mit App in den App-Ordner legen. Beim nächsten Start ist sie da.").color(theme::TEXT_MUTED));
        }
        let ctx = ui.ctx().clone();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let abstand = 12.0;
            let verfuegbar = ui.available_width() - 4.0;
            let spalten = ((verfuegbar + abstand) / (270.0 + abstand)).floor().max(1.0) as usize;
            let breite = (verfuegbar - abstand * (spalten - 1) as f32) / spalten as f32;
            let apps = self.katalog.apps.clone();
            for reihe in apps.chunks(spalten) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = abstand;
                    for app in reihe {
                        let tab = self.tabs.iter().find(|t| t.app.id == app.id);
                        let status = match tab.map(|t| t.zustand) {
                            Some(Zustand::Wartet) => ("Wartet auf Updates".to_string(), theme::BLUE),
                            Some(Zustand::Startet) => ("Startet".to_string(), theme::BLUE),
                            Some(Zustand::Eingebettet) if tab.is_some_and(|t| t.haengt) => ("Reagiert nicht".to_string(), theme::YELLOW),
                            Some(Zustand::Eingebettet | Zustand::EigenesFenster) => {
                                // Was die App im Titel meldet, etwa "3 ungelesen", dazu ihr Arbeitsspeicher
                                let mut teile = vec!["Läuft".to_string()];
                                if let Some(t) = tab {
                                    if let Some(rest) = titel_zusatz(&t.titel, &app.name) {
                                        teile.push(rest);
                                    }
                                    if let Some(b) = t.speicher {
                                        teile.push(speicher_text(b));
                                    }
                                }
                                (teile.join(" · "), theme::RUNNING)
                            }
                            Some(Zustand::Beendet(Some(c))) if c != 0 => (format!("Abgestürzt · Code {c}"), theme::RED),
                            Some(Zustand::Beendet(_)) => ("Beendet".to_string(), theme::TEXT_MUTED),
                            Some(Zustand::Fehler) => ("Start fehlgeschlagen".to_string(), theme::RED),
                            None => (app.exe.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(), theme::TEXT_MUTED),
                        };
                        let icon = self.icon(&ctx, app);
                        let update = self.update_text(&app.id, false);
                        let r = karte(ui, app, icon.as_ref(), breite, &status, update, self.akzent);
                        if r.clicked() {
                            aktion = Some(Aktion::Oeffnen(Box::new(app.clone())));
                        }
                        r.context_menu(|ui| {
                            if ui.button("Öffnen").clicked() {
                                aktion = Some(Aktion::Oeffnen(Box::new(app.clone())));
                                ui.close();
                            }
                            if ui.button("Im Ordner zeigen").clicked() {
                                fenster::im_ordner_zeigen(&app.exe);
                                ui.close();
                            }
                            if ui.button("Entfernen").clicked() {
                                self.entfernen_frage = Some(app.clone());
                                ui.close();
                            }
                        });
                    }
                });
                ui.add_space(abstand - ui.spacing().item_spacing.y);
            }
            if !self.katalog.hinweise.is_empty() {
                ui.add_space(12.0);
                theme::section_title(ui, "Nicht geladen", self.akzent);
                for h in &self.katalog.hinweise {
                    ui.label(RichText::new(h).color(theme::TEXT_MUTED));
                }
            }
        });
        aktion
    }

    fn einstellungen_seite(&mut self, ui: &mut egui::Ui) {
        theme::page_title(ui, "Einstellungen", self.akzent);
        ui.add_space(10.0);
        theme::section_title(ui, "Darstellung", self.akzent);
        egui::Grid::new("darstellung").num_columns(2).spacing([24.0, 10.0]).min_col_width(160.0).show(ui, |ui| {
            ui.label("Akzentfarbe");
            ui.horizontal(|ui| {
                let mut eigene = self.entwurf.akzent.is_some();
                ui.radio_value(&mut eigene, false, "Windows-Farbe");
                ui.radio_value(&mut eigene, true, "Eigene");
                if eigene {
                    let mut rgb = self.entwurf.akzent.unwrap_or(self.akzent_rgb());
                    egui::color_picker::color_edit_button_srgb(ui, &mut rgb);
                    self.entwurf.akzent = Some(rgb);
                } else {
                    self.entwurf.akzent = None;
                }
            });
            ui.end_row();
        });
        ui.label(RichText::new("Offene Apps übernehmen eine neue Farbe beim nächsten Öffnen").small().color(theme::TEXT_MUTED));
        ui.add_space(18.0);
        theme::section_title(ui, "Apps", self.akzent);
        egui::Grid::new("apps").num_columns(2).spacing([24.0, 10.0]).min_col_width(160.0).show(ui, |ui| {
            ui.label("App-Ordner");
            ui.horizontal(|ui| {
                let standard = einstellungen::standard_ordner().display().to_string();
                ui.add(egui::TextEdit::singleline(&mut self.ordner_text).hint_text(standard).desired_width(420.0));
                if ui.button("Standard").clicked() {
                    self.ordner_text.clear();
                }
            });
            ui.end_row();
            ui.label("Beim Start");
            ui.checkbox(&mut self.entwurf.tabs_wiederherstellen, "Zuletzt offene Apps wieder öffnen");
            ui.end_row();
            ui.label("Abstürze");
            ui.checkbox(&mut self.entwurf.abstuerze_neu_starten, "Abgestürzte Apps neu starten, höchstens dreimal in zehn Minuten");
            ui.end_row();
        });
        ui.add_space(18.0);
        theme::section_title(ui, "Hintergrund", self.akzent);
        egui::Grid::new("hintergrund").num_columns(2).spacing([24.0, 10.0]).min_col_width(160.0).show(ui, |ui| {
            ui.label("Windows");
            ui.checkbox(&mut self.entwurf.mit_windows_starten, "Beim Anmelden starten");
            ui.end_row();
            ui.label("Schließen");
            ui.checkbox(&mut self.entwurf.infobereich, "Im Infobereich weiterlaufen, die Apps arbeiten weiter");
            ui.end_row();
            ui.label("Tastenkürzel");
            ui.checkbox(&mut self.entwurf.kuerzel, "Strg+Alt+Leertaste holt die Umgebung von überall nach vorn");
            ui.end_row();
        });
        ui.label(
            RichText::new("Mit beidem startet die Umgebung beim Anmelden versteckt im Infobereich. Beenden über Rechtsklick auf das Symbol.")
                .small()
                .color(theme::TEXT_MUTED),
        );
        ui.add_space(18.0);
        theme::section_title(ui, "Updates", self.akzent);
        egui::Grid::new("updates").num_columns(2).spacing([24.0, 10.0]).min_col_width(160.0).show(ui, |ui| {
            ui.label("Beim Start");
            ui.checkbox(&mut self.entwurf.updates_beim_start, "Einmal auf GitHub nach Updates suchen und sie installieren");
            ui.end_row();
            ui.label("GitHub-Token");
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.token_text).password(true).hint_text("nur für private Repos").desired_width(320.0));
                ui.hyperlink_to("Token erstellen ->", "https://github.com/settings/personal-access-tokens/new");
            });
            ui.end_row();
        });
        ui.label(
            RichText::new("Fine-grained Token mit Leserecht auf Contents für die Repos der Umgebung und der Apps. Gespeichert verschlüsselt für deinen Windows-Nutzer.")
                .small()
                .color(theme::TEXT_MUTED),
        );
        let mut zeilen: Vec<(String, String, (String, Color32))> = Vec::new();
        if let Some(t) = self.update_text(UMGEBUNG, true) {
            zeilen.push(("App-Umgebung".into(), updates::repo_aus(env!("CARGO_PKG_REPOSITORY")).unwrap_or_default(), t));
        }
        for app in &self.katalog.apps {
            let repo = app.quelle.as_ref().map(|q| q.repo.clone());
            let text = match (&repo, self.update_text(&app.id, true)) {
                (_, Some(t)) => t,
                (Some(_), None) => ("Beim nächsten Start".into(), theme::TEXT_MUTED),
                (None, None) => ("Ohne GitHub-Repo".into(), theme::TEXT_MUTED),
            };
            zeilen.push((app.name.clone(), repo.unwrap_or_default(), text));
        }
        if !zeilen.is_empty() {
            ui.add_space(8.0);
            egui::Grid::new("update_stand").num_columns(3).spacing([24.0, 6.0]).min_col_width(160.0).show(ui, |ui| {
                for (name, repo, (text, farbe)) in zeilen {
                    ui.label(name);
                    ui.label(RichText::new(repo).color(theme::TEXT_MUTED));
                    ui.label(RichText::new(text).color(farbe));
                    ui.end_row();
                }
            });
        }
        ui.add_space(18.0);
        theme::section_title(ui, "Info", self.akzent);
        ui.horizontal(|ui| {
            let build = option_env!("APP_UMGEBUNG_BUILD").map(|n| format!("Build {n}")).unwrap_or_else(|| "eigener Build".into());
            ui.label(format!("App-Umgebung {} · {build}", env!("CARGO_PKG_VERSION")));
            ui.add_space(12.0);
            if ui.button("Protokoll öffnen").on_hover_text("Was beim Starten, Einbetten und bei Updates passiert ist").clicked() {
                fenster::ordner_oeffnen(&self.konfig.join("protokoll.txt"));
            }
            if ui.button("Einstellungsordner").clicked() {
                fenster::ordner_oeffnen(&self.konfig);
            }
            if let Some(repo) = updates::repo_aus(env!("CARGO_PKG_REPOSITORY")) {
                ui.hyperlink_to("Releases auf GitHub ->", format!("https://github.com/{repo}/releases"));
            }
        });
        ui.add_space(22.0);
        ui.horizontal(|ui| {
            if theme::action_button(ui, "Speichern", self.akzent).clicked() {
                self.speichern(ui.ctx());
            }
            ui.add_space(4.0);
            if ui.add_sized([110.0, 32.0], egui::Button::new("Verwerfen")).clicked() {
                self.entwurf = self.einst.clone();
                self.token_text = self.einst.token().unwrap_or_default();
                self.ordner_text = self.einst.app_ordner.as_ref().map(|p| p.display().to_string()).unwrap_or_default();
            }
            if let Some((t, m)) = &self.meldung {
                if t.elapsed() < Duration::from_secs(4) {
                    ui.add_space(8.0);
                    ui.label(RichText::new(m).color(theme::PROGRESS));
                }
            }
        });
        ui.add_space(28.0);
        ui.label(
            RichText::new(format!("App-Umgebung {} · SDK {} · {}", env!("CARGO_PKG_VERSION"), SDK_VERSION, self.konfig.display()))
                .small()
                .color(theme::TEXT_MUTED),
        );
    }

    fn speichern(&mut self, ctx: &egui::Context) {
        let mut neu = self.entwurf.clone();
        let text = self.ordner_text.trim();
        neu.app_ordner = (!text.is_empty()).then(|| PathBuf::from(text));
        neu.offene_tabs = self.einst.offene_tabs.clone();
        neu.aktiver_tab = self.einst.aktiver_tab.clone();
        if self.token_text.trim() != self.einst.token().unwrap_or_default() {
            neu.token_setzen(&self.token_text);
        }
        if neu.akzent != self.einst.akzent {
            self.akzent = theme::accent(neu.akzent);
            theme::apply(ctx, self.akzent);
        }
        let ordner_neu = neu.app_ordner != self.einst.app_ordner;
        self.einst = neu;
        self.entwurf = self.einst.clone();
        self.infobereich_einrichten();
        self.autostart_abgleichen();
        self.kuerzel_abgleichen();
        if ordner_neu {
            self.ordner = einstellungen::app_ordner(&self.einst);
            einstellungen::ordner_anlegen(&self.ordner);
            self.neu_einlesen();
        }
        let text = match self.einst.speichern(&self.konfig) {
            Ok(()) => "Gespeichert".to_string(),
            Err(e) => format!("Nicht gespeichert · {e}"),
        };
        self.meldung = Some((Instant::now(), text));
    }

    // ---------------------------------------------------------------- App-Tab ohne Fenster

    fn app_seite(&mut self, ui: &mut egui::Ui, i: usize) -> Option<Aktion> {
        let mut aktion = None;
        let tab = &self.tabs[i];
        theme::page_title(ui, &tab.app.name, self.akzent);
        ui.add_space(6.0);
        let (text, farbe) = match tab.zustand {
            Zustand::Startet if tab.prozess.as_ref().is_some_and(|p| p.gestartet.elapsed() > FENSTER_FRIST) => {
                ("Kein Fenster gefunden".to_string(), theme::YELLOW)
            }
            Zustand::Wartet => ("Wartet auf Updates".to_string(), theme::BLUE),
            Zustand::Startet => ("Startet".to_string(), theme::BLUE),
            Zustand::Eingebettet => ("Läuft".to_string(), theme::RUNNING),
            Zustand::EigenesFenster => ("Läuft in eigenem Fenster".to_string(), theme::RUNNING),
            Zustand::Beendet(Some(c)) if c != 0 => match tab.neustart_um {
                Some(t) => (format!("Abgestürzt · Code {c} · startet in {} s neu", t.saturating_duration_since(Instant::now()).as_secs() + 1), theme::YELLOW),
                None => (format!("Abgestürzt · Code {c}"), theme::RED),
            },
            Zustand::Beendet(_) => ("Beendet".to_string(), theme::TEXT_MUTED),
            Zustand::Fehler => ("Start fehlgeschlagen".to_string(), theme::RED),
        };
        ui.horizontal(|ui| {
            if matches!(tab.zustand, Zustand::Startet | Zustand::Wartet) {
                ui.add(egui::Spinner::new().size(14.0).color(farbe));
            }
            ui.label(RichText::new(text).size(15.0).color(farbe));
        });
        let hinweis = match tab.zustand {
            Zustand::EigenesFenster if tab.hinweis.is_empty() && !fenster::EINBETTEN => "Einbetten gibt es nur unter Windows".to_string(),
            Zustand::EigenesFenster if tab.hinweis.is_empty() => "In app.toml steht einbetten = false".to_string(),
            _ => tab.hinweis.clone(),
        };
        if !hinweis.is_empty() {
            ui.label(RichText::new(hinweis).color(theme::TEXT_MUTED));
        }
        ui.label(RichText::new(tab.app.exe.display().to_string()).small().color(theme::TEXT_MUTED));
        ui.add_space(14.0);
        let startet_lange = tab.zustand == Zustand::Startet && tab.prozess.as_ref().is_some_and(|p| p.gestartet.elapsed() > FENSTER_FRIST);
        ui.horizontal(|ui| match tab.zustand {
            Zustand::Beendet(_) | Zustand::Fehler => {
                if theme::action_button(ui, "Neu starten", theme::RUNNING).clicked() {
                    aktion = Some(Aktion::NeuStarten(i));
                }
                if ui.add_sized([130.0, 32.0], egui::Button::new("Tab schließen")).clicked() {
                    aktion = Some(Aktion::Schliessen(i));
                }
            }
            Zustand::EigenesFenster => {
                // Gelöst: zurück in den Tab oder das Fenster nach vorn holen
                if let (true, Some(f)) = (tab.app.einbetten && fenster::EINBETTEN, tab.fenster) {
                    if theme::action_button(ui, "Zurück in den Tab", self.akzent).clicked() {
                        aktion = Some(Aktion::Einbetten(i));
                    }
                    if ui.add_sized([130.0, 32.0], egui::Button::new("Fenster zeigen")).clicked() {
                        fenster::nach_vorn(f);
                    }
                }
                if theme::action_button(ui, "Beenden", theme::RED).clicked() {
                    aktion = Some(Aktion::Schliessen(i));
                }
                if ui.add_sized([130.0, 32.0], egui::Button::new("Neu starten")).clicked() {
                    aktion = Some(Aktion::NeuStarten(i));
                }
            }
            Zustand::Startet if startet_lange => {
                if theme::action_button(ui, "Beenden", theme::RED).clicked() {
                    aktion = Some(Aktion::Schliessen(i));
                }
                if ui.add_sized([130.0, 32.0], egui::Button::new("Neu starten")).clicked() {
                    aktion = Some(Aktion::NeuStarten(i));
                }
            }
            _ => {}
        });
        let log = tab.prozess.as_ref().map(|p| p.log_zeilen()).unwrap_or_default();
        if !log.is_empty() {
            ui.add_space(18.0);
            theme::section_title(ui, "Ausgabe", self.akzent);
            egui::Frame::new().fill(theme::CARD).stroke(Stroke::new(1.0, theme::BORDER)).corner_radius(theme::RADIUS).inner_margin(10).show(ui, |ui| {
                egui::ScrollArea::vertical().auto_shrink([false, false]).stick_to_bottom(true).show(ui, |ui| {
                    for z in log.iter().rev().take(300).rev() {
                        ui.label(RichText::new(z).monospace().size(12.0).color(theme::TEXT_SOFT));
                    }
                });
            });
        }
        aktion
    }

    fn fenstertitel_setzen(&mut self, ctx: &egui::Context) {
        let t = match self.aktiv {
            Some(i) => format!("{} · App-Umgebung", self.tabs[i].anzeigename()),
            None => "App-Umgebung".to_string(),
        };
        if t != self.fenstertitel {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(t.clone()));
            self.fenstertitel = t;
        }
    }
}

impl eframe::App for Umgebung {
    /// Läuft vor jedem Bild und auch, wenn das Fenster im Infobereich versteckt ist:
    /// Befehle, Updates, Prozesse und Neustarts. Gezeichnet wird hier nichts.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        while let Ok(b) = self.befehle.try_recv() {
            self.befehl(b);
        }
        while let Ok(e) = self.ib_rx.try_recv() {
            match e {
                infobereich::Ereignis::Zeigen => self.zeigen(),
                infobereich::Ereignis::Beenden => self.beenden_jetzt(),
            }
        }
        self.updates_verarbeiten(ctx);
        self.aktualisieren();
        self.infobereich_text();
        self.neustarts_ausfuehren();
        if self.pruefung_laeuft || self.github_laeuft || self.tabs.iter().any(|t| t.zustand == Zustand::Startet) {
            ctx.request_repaint_after(Duration::from_millis(100));
        } else if self.tabs.iter().any(|t| t.neustart_um.is_some()) {
            ctx.request_repaint_after(Duration::from_millis(250));
        } else if !self.tabs.is_empty() || !self.schliessend.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(500));
        } else if self.versteckt {
            // Versteckt und ohne Apps: selten nachsehen, Klicks im Infobereich wecken sowieso auf
            ctx.request_repaint_after(Duration::from_secs(2));
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.bilder += 1;
        if self.bilder == 1 {
            protokoll!("Erstes Bild");
        }
        // Schließen versteckt die Umgebung, wenn der Infobereich an ist
        if ctx.input(|i| i.viewport().close_requested()) && self.infobereich.is_some() && !self.beenden {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.verstecken();
        }
        self.tastatur(&ctx);

        let mut aktion = None;
        let leiste = egui::Frame::new().fill(theme::BAR);
        egui::Panel::top("tabs").frame(leiste).exact_size(LEISTE).show(ui, |ui| aktion = self.tab_leiste(ui));

        let mut inhalt = None;
        match self.aktiv {
            None => {
                let seite = egui::Frame::new().fill(theme::BG).inner_margin(egui::Margin::symmetric(8, 0));
                egui::Panel::left("navigation").frame(seite).resizable(false).exact_size(200.0).show(ui, |ui| self.seitenleiste(ui));
                let rahmen = egui::Frame::central_panel(&ctx.global_style()).inner_margin(egui::Margin { left: 20, right: 16, top: 14, bottom: 10 });
                egui::CentralPanel::default().frame(rahmen).show(ui, |ui| match self.seite {
                    Seite::Apps => {
                        if let Some(a) = self.apps_seite(ui) {
                            aktion = Some(a);
                        }
                    }
                    Seite::Einstellungen => self.einstellungen_seite(ui),
                });
            }
            Some(i) => {
                let eingebettet = self.tabs[i].zustand == Zustand::Eingebettet;
                let rahmen = if eingebettet {
                    egui::Frame::new().fill(theme::BG)
                } else {
                    egui::Frame::new().fill(theme::BG).inner_margin(egui::Margin { left: 28, right: 24, top: 22, bottom: 16 })
                };
                egui::CentralPanel::default().frame(rahmen).show(ui, |ui| {
                    if eingebettet {
                        inhalt = Some(ui.max_rect());
                    } else if let Some(a) = self.app_seite(ui, i) {
                        aktion = Some(a);
                    }
                });
            }
        }
        if self.aktiv.is_none() {
            self.dateien_ablegen(&ctx);
        }
        if let Some(a) = aktion {
            self.ausfuehren(a);
            ctx.request_repaint();
        }
        // Immer platzieren: Auch über einer Statusseite darf kein App-Fenster liegen bleiben.
        // Die Fläche ist für alle App-Tabs dieselbe, ein Tab-Wechsel in diesem Bild passt also.
        self.fenster_platzieren(&ctx, inhalt.filter(|_| self.aktiv.is_some()));
        self.fenstertitel_setzen(&ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        protokoll!("Umgebung schließt · {} Tabs", self.tabs.len());
        self.einst.offene_tabs = self.tabs.iter().filter(|t| t.laeuft()).map(|t| t.app.id.clone()).collect();
        self.einst.aktiver_tab = self.aktiv.map(|i| self.tabs[i].app.id.clone());
        let _ = self.einst.speichern(&self.konfig);
        let mut warten: Vec<JoinHandle<()>> = self.schliessend.drain(..).collect();
        for tab in self.tabs.drain(..) {
            if let Some(p) = tab.prozess {
                warten.push(p.schliessen(tab.fenster, SCHLIESS_FRIST));
            }
        }
        for h in warten {
            let _ = h.join();
        }
        protokoll!("Alle Apps beendet");
    }
}

/// Fenster-Handle der Umgebung, nur unter Windows
fn host_fenster(cc: &eframe::CreationContext<'_>) -> Option<Hwnd> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match cc.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
        _ => None,
    }
}

pub fn programmsymbol() -> egui::IconData {
    eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")).unwrap_or_default()
}

// -------------------------------------------------------------------- Bausteine

struct TabAnsicht<'a> {
    text: &'a str,
    icon: Option<&'a egui::TextureHandle>,
    monogramm: Option<char>,
    aktiv: bool,
    schliessbar: bool,
    laedt: bool,
    gedimmt: bool,
    /// Text in Gelb, etwa wenn die App nicht reagiert
    warnung: bool,
}

/// Ein Tab der Kopfleiste. Aktiv: Text im Akzent und Akzentlinie unten. Hover: Text im Akzent.
/// Gibt die Antwort des Tabs zurück und ob das Kreuz oder die mittlere Maustaste ihn schließen soll.
fn tab_zeichnen(ui: &mut egui::Ui, id: egui::Id, breite: f32, a: TabAnsicht, akzent: Color32) -> (egui::Response, bool) {
    let (rect, _) = ui.allocate_exact_size(vec2(breite, LEISTE), Sense::hover());
    let resp = ui.interact(rect, id, Sense::click_and_drag());
    let ueber = ui.rect_contains_pointer(rect);
    let h = ui.ctx().animate_bool_with_time(id.with("h"), ueber && !a.aktiv, theme::EASE);
    let painter = ui.painter().clone();
    let fill = if a.aktiv { theme::BG } else { theme::BAR.lerp_to_gamma(theme::SURFACE, h) };
    painter.rect_filled(rect, 0.0, fill);
    painter.vline(rect.right() - 0.5, rect.y_range(), Stroke::new(1.0, theme::BORDER));
    if a.aktiv {
        painter.rect_filled(Rect::from_min_max(pos2(rect.left(), rect.bottom() - 2.0), rect.right_bottom()), 0.0, akzent);
    }
    let farbe = if a.warnung {
        theme::YELLOW
    } else if resp.is_pointer_button_down_on() && !a.aktiv {
        theme::TEXT_STRONG
    } else if a.aktiv {
        akzent
    } else if a.gedimmt {
        theme::TEXT_MUTED.lerp_to_gamma(akzent, h)
    } else {
        theme::TEXT_SOFT.lerp_to_gamma(akzent, h)
    };
    let mut x = rect.left() + 12.0;
    let symbol = Rect::from_min_size(pos2(x, rect.center().y - 8.0), vec2(16.0, 16.0));
    let hat_symbol = a.laedt || a.icon.is_some() || a.monogramm.is_some();
    if a.laedt {
        egui::Spinner::new().size(13.0).color(akzent).paint_at(ui, symbol);
    } else if let Some(t) = a.icon {
        let tint = if a.gedimmt { Color32::from_white_alpha(110) } else { Color32::WHITE };
        painter.image(t.id(), symbol, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), tint);
    } else if let Some(c) = a.monogramm {
        monogramm(&painter, symbol, c, if a.gedimmt { theme::TEXT_MUTED } else { akzent }, 11.0);
    }
    if hat_symbol {
        x += 24.0;
    }
    let kreuz = Rect::from_center_size(pos2(rect.right() - 17.0, rect.center().y), vec2(18.0, 18.0));
    let ende = if a.schliessbar { kreuz.left() - 6.0 } else { rect.right() - 12.0 };
    let galley = gekuerzt(ui, a.text, 13.0, (ende - x).max(10.0), farbe);
    painter.galley(pos2(x, rect.center().y - galley.size().y / 2.0), galley, farbe);
    let mut schliessen = false;
    if a.schliessbar {
        if ueber || a.aktiv {
            let k = ui.interact(kreuz, id.with("x"), Sense::click());
            let c = if k.hovered() {
                painter.rect_filled(kreuz, CornerRadius::same(theme::RADIUS), theme::HOVER);
                theme::TEXT_STRONG
            } else {
                theme::TEXT_MUTED
            };
            painter.text(kreuz.center(), Align2::CENTER_CENTER, "×", FontId::proportional(15.0), c);
            schliessen = k.clicked();
        }
        schliessen |= resp.middle_clicked();
    }
    if ueber {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    (resp, schliessen)
}

/// Menüpunkt der Kopfleiste: 12 px in Text leise, bei Hover Rahmen und Text im Akzent
fn leisten_knopf(ui: &mut egui::Ui, rect: Rect, text: &str, akzent: Color32, farbe: Option<Color32>) -> egui::Response {
    let resp = ui.interact(rect, egui::Id::unique(("leiste", text)), Sense::click());
    let h = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), theme::EASE);
    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same(theme::RADIUS),
        theme::BG,
        Stroke::new(1.0, theme::BORDER.lerp_to_gamma(akzent, h)),
        StrokeKind::Inside,
    );
    let ruhe = farbe.unwrap_or(theme::TEXT_MUTED);
    let farbe = if resp.is_pointer_button_down_on() { theme::TEXT_STRONG } else { ruhe.lerp_to_gamma(akzent, h) };
    painter.text(rect.center(), Align2::CENTER_CENTER, text, FontId::proportional(12.0), farbe);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

/// Kachel einer App. Hover: Fläche heller, Rahmen und Name im Akzent.
fn karte(
    ui: &mut egui::Ui,
    app: &AppEintrag,
    icon: Option<&egui::TextureHandle>,
    breite: f32,
    status: &(String, Color32),
    update: Option<(String, Color32)>,
    akzent: Color32,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(breite, 88.0), Sense::click());
    let h = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), theme::EASE);
    let painter = ui.painter().clone();
    painter.rect(
        rect,
        CornerRadius::same(theme::RADIUS),
        theme::CARD.lerp_to_gamma(theme::CARD_HOVER, h),
        Stroke::new(1.0, theme::BORDER.lerp_to_gamma(akzent, h)),
        StrokeKind::Inside,
    );
    let symbol = Rect::from_min_size(rect.min + vec2(16.0, 16.0), vec2(40.0, 40.0));
    match icon {
        Some(t) => {
            painter.image(t.id(), symbol, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }
        None => monogramm(&painter, symbol, app.name.chars().next().unwrap_or('?'), akzent, 20.0),
    }
    let x = symbol.right() + 14.0;
    let platz = (rect.right() - 14.0 - x).max(20.0);
    // Update-Stand oben rechts, klein
    let mut name_platz = platz;
    if let Some((text, farbe)) = update {
        let g = gekuerzt(ui, &text, 11.0, platz * 0.45, farbe);
        name_platz = (platz - g.size().x - 10.0).max(20.0);
        painter.galley(pos2(rect.right() - 14.0 - g.size().x, rect.top() + 17.0), g, farbe);
    }
    let name_farbe = theme::TEXT.lerp_to_gamma(akzent, h);
    let name = gekuerzt(ui, &app.name, 15.0, name_platz, name_farbe);
    painter.galley(pos2(x, rect.top() + 14.0), name, name_farbe);
    if !app.beschreibung.is_empty() {
        let b = gekuerzt(ui, &app.beschreibung, 12.0, platz, theme::TEXT_MUTED);
        painter.galley(pos2(x, rect.top() + 38.0), b, theme::TEXT_MUTED);
    }
    let s = gekuerzt(ui, &status.0, 11.0, platz, status.1);
    painter.galley(pos2(x, rect.bottom() - 26.0), s, status.1);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

/// Anfangsbuchstabe auf getönter Fläche, wenn die App kein Symbol hat
fn monogramm(painter: &egui::Painter, rect: Rect, c: char, akzent: Color32, groesse: f32) {
    painter.rect(rect, CornerRadius::same(theme::RADIUS), theme::mix(theme::BG, akzent, 0.16), Stroke::new(1.0, theme::mix(theme::BORDER, akzent, 0.5)), StrokeKind::Inside);
    painter.text(rect.center(), Align2::CENTER_CENTER, c.to_uppercase().to_string(), FontId::proportional(groesse), akzent);
}

/// Pfad mit höchstens `max` Zeichen, vorne gekürzt: das Ende sagt mehr
fn kurzer_pfad(p: &std::path::Path, max: usize) -> String {
    let s = p.display().to_string();
    let n = s.chars().count();
    if n <= max {
        return s;
    }
    let rest: String = s.chars().skip(n - (max - 1)).collect();
    format!("…{rest}")
}

/// Einzeiliger Text, der mit … endet, wenn er nicht passt
fn gekuerzt(ui: &egui::Ui, text: &str, groesse: f32, breite: f32, farbe: Color32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), FontId::proportional(groesse), farbe);
    job.wrap = egui::text::TextWrapping { max_width: breite, max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    ui.fonts_mut(|f| f.layout_job(job))
}

/// Was eine App hinter ihrem Namen in den Titel schreibt: "Deal-App · 3 ungelesen" ergibt "3 ungelesen"
fn titel_zusatz(titel: &str, name: &str) -> Option<String> {
    let rest = titel.strip_prefix(name)?.trim_start_matches([' ', '·', '-', '–', '(', ':']).trim_end_matches(')').trim();
    (!rest.is_empty()).then(|| rest.to_string())
}

/// Arbeitsspeicher kurz: "85 MB", "1,2 GB"
fn speicher_text(b: u64) -> String {
    let mb = b as f64 / 1_048_576.0;
    if mb >= 1024.0 { format!("{:.1} GB", mb / 1024.0).replace('.', ",") } else { format!("{mb:.0} MB") }
}

#[cfg(test)]
mod tests {
    use super::{speicher_text, titel_zusatz};

    #[test]
    fn zusatz_aus_dem_titel() {
        assert_eq!(titel_zusatz("Deal-App · 3 ungelesen", "Deal-App").as_deref(), Some("3 ungelesen"));
        assert_eq!(titel_zusatz("Deal-App (3 ungelesen)", "Deal-App").as_deref(), Some("3 ungelesen"));
        assert_eq!(titel_zusatz("Deal-App", "Deal-App"), None);
        assert_eq!(titel_zusatz("Vorlage", "Vorlage-App"), None);
    }

    #[test]
    fn speicher_kurz() {
        assert_eq!(speicher_text(85 * 1_048_576), "85 MB");
        assert_eq!(speicher_text(1_288_490_189), "1,2 GB");
        assert_eq!(speicher_text(0), "0 MB");
    }
}
