# Rust-App-Umgebung

Ein Programm, das alle Rust-Apps als Tabs in einem Fenster öffnet, ähnlich wie ein Browser. Neue Apps kommen in den App-Ordner und sind beim nächsten Start da, ohne weiteres Zutun. Design: Minimal Dark.

```
┌ Start │ PC-Check × │ Deal-App (3 ungelesen) × │                 Neu starten ┐
├─────────────────────────────────────────────────────────────────────────────┤
│                                                                             │
│                 hier läuft die App des aktiven Tabs                         │
│                                                                             │
└─────────────────────────────────────────────────────────────────────────────┘
```

## Start

1. Unter **Actions** den letzten Lauf von "Windows" öffnen und das Artefakt **App-Umgebung** laden.
2. Entpacken und `app-umgebung.exe` starten. Eine Installation ist nicht nötig.
3. Die exe der Apps in den Ordner `apps` neben `app-umgebung.exe` legen. "Ordner öffnen" auf der Startseite führt direkt hin.
4. Umgebung neu starten oder auf der Startseite "Neu einlesen" drücken. Jede App ist jetzt eine Kachel, ein Klick öffnet sie als Tab.

## Apps in den App-Ordner legen

| So liegt die App | Ergebnis |
|---|---|
| `apps\pc-check.exe` | App "PC-Check" |
| `apps\Deal-App\deal-app.exe` mit weiteren Dateien | App aus dem Unterordner |
| Unterordner mit mehreren exe | `app.toml` wählt die richtige, sonst ein Hinweis auf der Startseite |
| Konsolenprogramm wie `deal-server.exe` | wird übersprungen |

Name und Beschreibung der Kachel kommen aus den Versionsinfos der exe, `ProductName` und `FileDescription`, das Symbol aus der exe. Fehlen sie, nimmt die Umgebung den Dateinamen. Eine `app.toml` im Unterordner überschreibt alles:

```toml
name = "Meine App"
beschreibung = "Was sie tut"
exe = "meine-app.exe"
args = []
einbetten = true      # false: App öffnet ihr eigenes Fenster
icon = "icon.png"
```

## Bedienung

| Aktion | Weg |
|---|---|
| App öffnen | Kachel auf der Startseite. Ist sie schon offen, springt die Umgebung zu ihrem Tab |
| Tab wechseln | Klick, Strg+Tab, Strg+Umschalt+Tab, Strg+1 bis 9 |
| Startseite | Tab "Start" oder Strg+T |
| App schließen | × am Tab oder mittlere Maustaste |
| App neu starten | "Neu starten" rechts in der Leiste |
| Abgestürzte App | Der Tab zeigt Code und letzte Ausgabe, "Neu starten" startet sie wieder |

Die Tastenkürzel gehen auch, wenn eine App den Fokus hat, sofern sie das SDK nutzt.

Einstellungen: Akzentfarbe, Windows-Farbe oder eigene, App-Ordner und ob die zuletzt offenen Apps beim Start wieder aufgehen. Gespeichert in `%APPDATA%\Rust-App-Umgebung\einstellungen.json`.

Was beim Starten, Einbetten und Beenden passiert, steht in `%APPDATA%\Rust-App-Umgebung\protokoll.txt`. Die Datei beginnt mit jedem Start neu.

## So funktioniert es

Jede App läuft als eigener Prozess. Die Umgebung startet sie, sucht ihr Fenster und macht es unter Windows zum rahmenlosen Kindfenster ihres eigenen Fensters. Stürzt eine App ab, läuft die Umgebung weiter.

- Inaktive Tabs liegen außer Sicht, nicht versteckt: Die Apps arbeiten im Hintergrund weiter.
- Beim Schließen bekommt eine App ein normales Schließen und 8 Sekunden Zeit, danach wird sie beendet.
- Stürzt die Umgebung ab, beendet Windows die Apps mit. Programme, die eine App startet, etwa der Browser für einen Link, bleiben.
- Die Umgebung zeichnet mit OpenGL, damit sie nicht über die App-Fenster malt.

Geprüft auf echtem Windows bei jedem Push: `.github/windows-test.ps1` startet die Umgebung mit einer App mit und einer ohne SDK und kontrolliert Einbetten, Tab-Wechsel aus der App, Tab-Titel, Startseite und sanftes Beenden.

### Apps mit und ohne SDK

Jede Windows-exe mit Fenster lässt sich öffnen. Mit der SDK-Datei `sdk/umgebung.rs` passt sie sich an die Umgebung an:

| | ohne SDK | mit SDK |
|---|---|---|
| Läuft als Tab | ja | ja |
| Fenster beim Start | blitzt kurz auf | startet außer Sicht |
| Tastenkürzel der Umgebung in der App | nein | ja |
| Akzentfarbe der Umgebung | nein | ja |
| Design Minimal Dark | selbst gebaut | eingebaut, `umgebung::theme` |

Umstellen: `sdk/umgebung.rs` als `src/umgebung.rs` in die App kopieren, `mod umgebung;` eintragen und `eframe::run_native` durch `umgebung::run_native` ersetzen. Die Vorlage in `vorlage/` zeigt eine vollständige App.

## Plugin für Claude Code

`plugin/` enthält das Plugin **rust-app-umgebung** mit dem Skill `umgebung-app`. Damit baut Claude jede neue App gleich passend: SDK-Datei, Minimal Dark, build.rs für Name und Symbol, Windows-Workflow und die Regeln, die eine App in der Umgebung einhalten muss. Bestehende Apps stellt es auf Wunsch um.

Installieren in Claude Code:

```
/plugin marketplace add derBarbar03/Rust-App-Umgebung
/plugin install rust-app-umgebung@rust-app-umgebung
```

Der Workflow prüft bei jedem Push, dass die SDK-Kopie im Plugin `sdk/umgebung.rs` gleicht.

## Grenzen

- Einbetten gibt es nur unter Windows. Unter Linux startet die Umgebung die Apps in eigenen Fenstern.
- Hängt eine App ganz, kann das auch die Umgebung kurz bremsen, weil Windows die Eingaben eingebetteter Fenster koppelt.
- Eine neue Akzentfarbe übernehmen offene Apps erst beim nächsten Öffnen.
- Apps mit mehreren nativen Fenstern: Nur das Hauptfenster kommt in den Tab.

## Aufbau

| Pfad | Inhalt |
|---|---|
| `host/` | die Umgebung, `app-umgebung.exe` |
| `sdk/umgebung.rs` | SDK-Datei für Apps, mit dem Design |
| `vorlage/` | Beispiel-App mit SDK |
| `plugin/` | Claude-Code-Plugin |
| `.github/windows-test.ps1` | Test unter echtem Windows: Einbetten, Tab-Wechsel, Beenden |

## Entwickeln

```bash
cargo test --workspace
```

```bash
APP_UMGEBUNG_ORDNER=/pfad/zu/apps cargo run -p app-umgebung
```

`APP_UMGEBUNG_ORDNER` ersetzt den App-Ordner, `APP_UMGEBUNG_KONFIG` den Ordner der Einstellungen.
