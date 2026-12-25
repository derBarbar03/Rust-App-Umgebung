# Rust-App-Umgebung

Ein Programm, das alle Rust-Apps als Tabs in einem Fenster öffnet, ähnlich wie ein Browser. Neue Apps kommen in den App-Ordner und sind beim nächsten Start da, ohne weiteres Zutun. Beim Start holt die Umgebung Updates von GitHub, für sich und für jede App. Design: Minimal Dark.

```
┌ Start │ PC-Check × │ Deal-App (3 ungelesen) × │                 Neu starten ┐
├─────────────────────────────────────────────────────────────────────────────┤
│                                                                             │
│                 hier läuft die App des aktiven Tabs                         │
│                                                                             │
└─────────────────────────────────────────────────────────────────────────────┘
```

## Start

1. Unter **Releases** das neueste Release öffnen und `app-umgebung.exe` laden. Das ist das einzige Mal von Hand.
2. Die exe in einen eigenen Ordner legen und starten. Eine Installation ist nicht nötig.
3. Für private Repos in den **Einstellungen** unter Updates ein GitHub-Token eintragen, siehe unten.
4. Auf der Startseite **Von GitHub hinzufügen** wählen und `derBarbar03/Deal-App` eingeben, dann `derBarbar03/kleinanzeigen-pc-check`. Die Umgebung lädt jede App in den Ordner `apps` und hält sie ab dann aktuell.

Apps lassen sich auch von Hand in den Ordner `apps` legen. "Ordner öffnen" auf der Startseite führt direkt hin, "Neu einlesen" zeigt sie ohne Neustart.

## Updates

Beim Start sucht die Umgebung einmal auf GitHub nach Updates, für sich selbst und für jede App mit Repo. Während sie läuft, sucht sie nicht.

1. Die zuletzt offenen Apps warten kurz, bis die Prüfung fertig ist, und starten dann gleich in der neuen Version.
2. Hat sich die Umgebung selbst erneuert, startet sie einmal neu, bevor die Apps aufgehen.
3. Öffnet man eine App, während die Prüfung läuft, und kommt dann ein Update, zeigt ihr Tab "Update · Neu starten".

Die Umgebung nimmt die exe aus dem neuesten Release des Repos, prüft ihre SHA-256-Summe und tauscht sie aus. Eine laufende exe wird dafür nur umbenannt und beim nächsten Start gelöscht. Die Workflows aller drei Repos legen bei jedem Push auf den Standard-Branch ein Release `build-<Nummer>` an und behalten die letzten fünf.

Woher eine App ihre Updates bekommt, in dieser Reihenfolge:

| Quelle | Wann |
|---|---|
| `github = "besitzer/repo"` in `app.toml` | Unterordner mit eigener Angabe |
| Verknüpfung durch "Von GitHub hinzufügen" | gespeichert in `updates.json` |
| Feld `Repository` in den Versionsinfos der exe | setzt `build.rs` der App aus `repository` in `Cargo.toml` |

**GitHub-Token** für private Repos: auf GitHub unter Settings, Developer settings, **Fine-grained personal access tokens** einen Token anlegen. Repository access: nur die Repos der Umgebung und der Apps. Permissions: **Contents: Read-only**. Den Token in der Umgebung unter Einstellungen, Updates eintragen und speichern. Er liegt mit Windows-DPAPI verschlüsselt in `einstellungen.json`, nur dein Windows-Nutzer kann ihn lesen. Ohne Token gehen Updates nur aus öffentlichen Repos.

Nach einem Update steht auf der Startseite unter **Neu**, was sich geändert hat: die erste Zeile des Release-Textes, also der Commit-Nachricht, der ganze Text beim Darüberfahren. "Gelesen" räumt die Liste ab.

Fällt ein Lauf auf dem Standard-Branch aus, etwa weil die Actions-Minuten aufgebraucht waren, legt GitHub → Actions → Windows build →
„Run workflow“ auf dem Standard-Branch das Release nachträglich an, in allen drei Repos.

Die Prüfung beim Start lässt sich in den Einstellungen abschalten. Was passiert ist, steht in `protokoll.txt`.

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
github = "besitzer/repo"   # Quelle der Updates
asset = "meine-app.exe"    # Name der exe im Release, wenn er abweicht
```

## Bedienung

| Aktion | Weg |
|---|---|
| App öffnen | Kachel auf der Startseite. Ist sie schon offen, springt die Umgebung zu ihrem Tab |
| Tab wechseln | Klick, Strg+Tab, Strg+Umschalt+Tab, Strg+1 bis 9 |
| Startseite | Tab "Start" oder Strg+T |
| Tab schließen, wieder öffnen | × am Tab, Mittelklick oder Strg+W. Strg+Umschalt+T holt den zuletzt geschlossenen an seine Stelle zurück |
| App hinzufügen | exe in den App-Ordner legen, auf die Startseite ziehen oder "Von GitHub hinzufügen" |
| App schließen | × am Tab oder mittlere Maustaste |
| App neu starten | "Neu starten" rechts in der Leiste |
| Tab als eigenes Fenster | "Lösen" rechts in der Leiste, etwa für einen zweiten Bildschirm. Auf der Seite des Tabs holt "Zurück in den Tab" es wieder herein |
| Tabs umsortieren | Tab mit der Maus nach links oder rechts ziehen, die Reihenfolge bleibt beim nächsten Start |
| App im Explorer zeigen oder entfernen | Rechtsklick auf die Kachel. Entfernen legt die exe oder ihren Ordner nach Rückfrage in den Papierkorb, die Daten der App bleiben |
| Abgestürzte App | Der Tab zeigt Code und letzte Ausgabe, "Neu starten" startet sie wieder |

Die Tastenkürzel gehen auch, wenn eine App den Fokus hat, sofern sie das SDK nutzt.

**Hintergrund**: In den Einstellungen lässt sich die Umgebung beim Anmelden an Windows starten. Mit "Im Infobereich weiterlaufen" versteckt Schließen die Umgebung nur, die Apps arbeiten weiter, etwa die Überwachung in PC-Check. Klick auf das Symbol im Infobereich holt sie zurück, Rechtsklick, Beenden schließt sie wirklich. Beim Darüberfahren zeigt das Symbol die Titel der Apps, etwa "Deal-App · 3 ungelesen". Mit beidem startet sie beim Anmelden gleich versteckt. Mit dem Tastenkürzel an holt **Strg+Alt+Leertaste** die Umgebung von überall nach vorn, ist sie schon vorn, verschwindet sie wieder. Das Kürzel gilt systemweit, deshalb ist es erst nach dem Einschalten aktiv.

Auf den Kacheln laufender Apps steht, was sie im Titel melden, etwa "3 ungelesen", und ihr Arbeitsspeicher wie im Task-Manager. Reagiert eine eingebettete App nicht mehr, steht im Tab gelb "reagiert nicht", "Neu starten" rechts in der Leiste beendet und startet sie neu.

**Nur eine Umgebung**: Ein zweiter Start holt die laufende Umgebung nach vorn, statt alle Apps doppelt zu starten.

**Abstürze**: Stürzt eine App ab, startet die Umgebung sie nach drei Sekunden neu, höchstens dreimal in zehn Minuten. Abschaltbar in den Einstellungen. Fenstergröße und Position merkt sich die Umgebung.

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
| Cursor in Textfeldern, solange die Umgebung aktiv ist | bei egui-Apps nicht sichtbar | ja (ab SDK 2) |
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
| `host/src/updates.rs` | Updates von GitHub: Release abfragen, laden, prüfen, austauschen |
| `.github/windows-test.ps1` | Test unter echtem Windows: Einbetten, Tab-Wechsel, Beenden |
| `.github/windows-update-test.ps1` | Test unter echtem Windows: App und Umgebung erneuern sich gegen das letzte Release |

## Entwickeln

```bash
cargo test --workspace
```

```bash
APP_UMGEBUNG_ORDNER=/pfad/zu/apps cargo run -p app-umgebung
```

`APP_UMGEBUNG_ORDNER` ersetzt den App-Ordner, `APP_UMGEBUNG_KONFIG` den Ordner der Einstellungen.
