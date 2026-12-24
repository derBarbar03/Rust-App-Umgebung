---
name: umgebung-app
description: Baut Rust-Desktop-Apps so, dass sie in der App-Umgebung des Nutzers laufen, einem Programm, das alle seine Apps als Tabs in einem Fenster öffnet, und dass sie das Design Minimal Dark tragen. Nutze diesen Skill immer, wenn eine neue Rust-App mit Oberfläche entsteht, eine bestehende egui- oder eframe-App geändert, erweitert oder umgestellt wird, oder wenn es um die App-Umgebung, ihren App-Ordner, umgebung.rs, app.toml oder das Einbetten als Tab geht. Das gilt auch, wenn der Nutzer die Umgebung nicht erwähnt. Enthält die SDK-Datei, eine Vorlage, build.rs, einen Windows-Workflow und die Regeln, die eine App in der Umgebung einhalten muss.
---

# App für die App-Umgebung

Der Nutzer lässt sich Rust-Apps schreiben und öffnet sie alle in der **App-Umgebung**, Repo `derBarbar03/Rust-App-Umgebung`. Die Umgebung ist ein eigenes Programm mit Tab-Leiste wie ein Browser. Beim Start liest sie ihren App-Ordner `apps\` neben `app-umgebung.exe` ein. Jede `.exe` dort wird eine Kachel, ohne weiteres Zutun. Öffnet der Nutzer eine App, startet die Umgebung sie als eigenen Prozess und setzt ihr Fenster unter Windows als Tab ein. Die App bleibt ein normales Programm und läuft genauso allein.

Beim Start sucht die Umgebung einmal auf GitHub nach Updates, für sich selbst und für jede App. Sie nimmt die exe aus dem neuesten Release des Repos der App und tauscht sie aus. Dafür braucht jede App ein Repo in `Cargo.toml` und einen Workflow, der bei jedem Push Releases anlegt.

Jede App, die du für diesen Nutzer baust, muss beides können: allein laufen und als Tab in der Umgebung. Dazu kommt das Design **Minimal Dark**, der Skill `minimal-dark-design` gilt immer mit.

## Regeln für jede App

1. **egui und eframe 0.38**, eine Oberfläche pro App. Kopf von `main.rs`: `#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]`. Die Umgebung lädt nur Programme mit Fenster, Konsolenprogramme überspringt sie.
2. **SDK-Datei**: `references/umgebung.rs` unverändert nach `src/umgebung.rs` kopieren, in `main.rs` `mod umgebung;`. Nie darin ändern, App-eigene Bausteine gehören in eigene Module. Braucht nur `eframe`.
3. **Start** mit `umgebung::run_native` statt `eframe::run_native`, gleiche Argumente. Allein ändert das nichts. In der Umgebung öffnet es das Fenster ohne Rahmen außerhalb des Bildschirms, die Umgebung holt es dann in den Tab. Es wendet außerdem Schrift und Design an.
4. **Design** über `use umgebung::theme;`. Das Modul ist das `theme.rs` aus `minimal-dark-design` mit allen Bausteinen: `nav_item`, `page_title`, `section_title`, `wide_button`, `action_button`, `list_row`, `fade`, `dialog_frame` und die Farben. Keine zweite `theme.rs` anlegen. Akzent mit `theme::accent(eigene_farbe)`: In der Umgebung gewinnt die Farbe der Umgebung, allein die eigene Wahl, sonst Windows, sonst Orange. Layout, Komponenten und Texte nach `minimal-dark-design`, also Kopfleiste `#191919`, Seitenleiste 200 px mit App-Namen im Akzent, Navigation mit `theme::nav_item`, Seitentitel im Akzent.
5. **Name und Beschreibung** stehen auf der Kachel. Sie kommen aus der exe: `build.rs` aus `references/build.rs` schreibt `ProductName` und `FileDescription` hinein, Beschreibung aus `description` in `Cargo.toml`. Symbol als `assets/icon.ico`, wenn vorhanden. Dafür `winresource` als Build-Abhängigkeit.
6. **Ein Fenster.** Keine weiteren nativen Fenster mit `show_viewport_deferred` oder `show_viewport_immediate`, die Umgebung bettet nur das Hauptfenster ein. Dialoge als `egui::Window` mit `theme::dialog_frame` oder als Seite.
7. **Fenster nicht selbst steuern.** Keine `ViewportCommand` für Minimieren, Maximieren, Vollbild, Position, Größe, Dekoration oder "immer oben". Den Fenstertitel darf die App setzen, etwa `"Deal-App (3 ungelesen)"`: Er erscheint im Tab.
8. **Tastenkürzel** Strg+Tab, Strg+Umschalt+Tab, Strg+T, Strg+Umschalt+T, Strg+W und Strg+1 bis 9 gehören der Umgebung, das SDK leitet sie weiter. Nicht selbst belegen.
9. **Arbeit im Hintergrund**, also Abrufe, Überwachung, Benachrichtigungen, in einem eigenen Thread. Die Oberfläche meldet sich mit `ctx.request_repaint()`. Inaktive Tabs laufen weiter.
10. **Daten** im Benutzerordner, etwa `dirs::config_dir()/<App>`, nicht neben der exe.
11. **Beenden**: Schließt der Nutzer den Tab oder die Umgebung, bekommt die App ein normales Schließen und hat 8 Sekunden für `on_exit`. Danach wird sie beendet. Speichern also zügig oder laufend.
12. **Weitere Programme** wie ein Server oder ein CLI-Tool dürfen im selben Repo liegen, als Konsolenprogramm. Die Umgebung lädt sie nicht.
13. **Updates**: `repository = "https://github.com/<besitzer>/<repo>"` in `Cargo.toml`, `build.rs` schreibt es als Feld `Repository` in die exe. Der Workflow legt bei jedem Push auf den Standard-Branch ein Release `build-<Nummer>` mit der exe an, Vorlage `references/windows.yml`. Der Name der exe im Release muss dem Dateinamen gleichen, den der Nutzer im App-Ordner hat. Liegen mehrere exe im Release, wählt `asset` in `app.toml` die richtige. Die Commit-Nachricht wird der Text des Release, die Umgebung zeigt ihre erste Zeile nach dem Update unter "Neu": also eine kurze, verständliche erste Zeile schreiben.
14. **Hintergrund macht die Umgebung.** Kein eigenes Symbol im Infobereich, kein eigener Autostart, keine eigene Neustart-Logik nach Abstürzen: Die Umgebung läuft im Infobereich weiter, startet mit Windows und startet abgestürzte Apps neu. Was weiterlaufen muss, gehört in einen Hintergrund-Thread, Regel 9, dann läuft es auch bei verstecktem Fenster.
15. **Meldungen** über Windows-Benachrichtigungen mit `notify-rust`, ein Klick öffnet den passenden Link: Muster `references/melden.rs`. Weitere Wege wie Telegram oder Discord als Option in den Einstellungen, mit "Testnachricht senden". Dazu eine Ruhezeit (an/aus, von bis in vollen Stunden, auch über Mitternacht), in der nichts gemeldet wird.
16. **Gleiche Bedienung in allen Apps.** Hat eine Seite eine Suche: Strg+F springt hinein, Esc leert sie, Hinweistext endet auf "· Strg+F". Listen bekommen einen Rechtsklick mit den häufigsten Aktionen. Exporte als CSV mit Semikolon, Dezimalkomma und BOM unter Downloads, danach den Ordner öffnen.
17. **Zustand im Fenstertitel**: Hat die App etwas Neues, steht es hinter dem Namen, etwa `Deal-App · 3 ungelesen` per `ViewportCommand::Title`, nur bei Änderung gesendet. Die Umgebung zeigt den Titel im Tab, den Zusatz auf der Kachel der Startseite und alle Titel am Symbol im Infobereich. Ohne Neues nur der Name.

## Neue App anlegen

1. `cargo new <name>`, dann aus `references/`: `Cargo.toml` übernehmen und Namen und `description` anpassen, `build.rs` mit `APP_NAME`, `main.rs` als Gerüst, `umgebung.rs` unverändert nach `src/`.
2. `windows.yml` nach `.github/workflows/`, `meine-app` durch den Paketnamen ersetzen. Der Workflow baut die exe und veröffentlicht sie als Release. `repository` in `Cargo.toml` auf das Repo der App setzen.
3. Gerüst ausbauen: Seiten in `Seite`, Inhalt in den Seitenfunktionen. `APP_NAME` in `main.rs` und `build.rs` gleich halten.
4. Prüfen wie unten.

## Bestehende App umstellen

1. `references/umgebung.rs` nach `src/umgebung.rs`, `mod umgebung;` in `main.rs`.
2. `eframe::run_native(` durch `umgebung::run_native(` ersetzen. Bei mehreren Aufrufen, etwa einem Rückfall von wgpu auf OpenGL, alle ersetzen.
3. Hat die App eine `theme.rs` aus `minimal-dark-design`: `mod theme;` durch `use umgebung::theme;` ersetzen und die Datei löschen. Eigene Ergänzungen darin vorher in ein eigenes Modul verschieben. `winreg` fällt weg, wenn es nur für die Akzentfarbe da war. Hat die App noch kein Minimal Dark, Oberfläche nach `minimal-dark-design` umbauen.
4. Fehlen Versionsinfos in der exe: `build.rs` und `winresource` ergänzen, Regel 5.
5. Updates einrichten, Regel 13: `repository` in `Cargo.toml`, Feld `Repository` in `build.rs`, Release-Schritt und `permissions: contents: write` im Workflow.
6. Regeln 6 bis 11 durchgehen, Verstöße beheben.

## In die Umgebung bringen

Am einfachsten auf der Startseite der Umgebung mit "Von GitHub hinzufügen" und `besitzer/repo`: Die Umgebung lädt die exe aus dem neuesten Release und hält sie ab dann aktuell. Von Hand geht es auch: exe aus dem Release in den App-Ordner legen, direkt als `apps\meine-app.exe` oder mit Zusatzdateien als `apps\Meine App\meine-app.exe`. Für private Repos braucht die Umgebung in ihren Einstellungen ein GitHub-Token mit Leserecht auf Contents.

Liegen in einem Unterordner mehrere exe, wählt `app.toml` die richtige:

```toml
name = "Meine App"            # sonst ProductName aus der exe, sonst Dateiname
beschreibung = "Was sie tut"  # sonst FileDescription
exe = "meine-app.exe"
args = []
einbetten = true              # false: eigenes Fenster statt Tab
github = "besitzer/repo"      # Quelle der Updates, sonst Feld Repository der exe
asset = "meine-app.exe"       # Name im Release, wenn er vom Dateinamen abweicht
```

## Prüfen

1. `cargo build` und `cargo test` grün, `cargo clippy` ohne neue Warnungen.
2. In `main.rs` steht `umgebung::run_native`, kein `eframe::run_native`. `src/umgebung.rs` gleicht `references/umgebung.rs` aufs Byte, Prüfung mit `cmp`.
3. Kein `show_viewport_`, kein `ViewportCommand` außer `Title`, keine Kürzel aus Regel 8.
4. `build.rs` setzt `ProductName`, `FileDescription` und `Repository`, `Cargo.toml` hat `description` und `repository`.
5. Der Workflow hat `permissions: contents: write` und den Release-Schritt, die exe im Release heißt wie die exe der App.
6. Oberfläche nach der Prüfliste von `minimal-dark-design`, mit Screenshot, wenn die App sich starten lässt.

## SDK aktualisieren

`SDK_VERSION` in `src/umgebung.rs` mit `references/umgebung.rs` vergleichen. Ist die Referenz neuer, Datei ersetzen und bauen. Die Quelle ist `sdk/umgebung.rs` im Repo der Umgebung, die Kopie im Plugin muss ihr gleichen, das prüft dort der Workflow.
