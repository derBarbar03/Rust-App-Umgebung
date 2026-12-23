#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! Vorlage: kleinste vollständige App für die App-Umgebung im Design Minimal Dark.
//! Läuft allein und als Tab in der Umgebung.

// Hier aus dem SDK-Ordner geladen. In eigenen Apps liegt eine Kopie in src/umgebung.rs,
// dann reicht `mod umgebung;`.
#[path = "../../sdk/umgebung.rs"]
mod umgebung;

use eframe::egui::{self, Color32, RichText};
use umgebung::theme;

const APP_NAME: &str = "Vorlage";

#[derive(PartialEq, Clone, Copy)]
enum Seite {
    Uebersicht,
    Notizen,
    Einstellungen,
}

struct App {
    seite: Seite,
    akzent: Color32,
    suche: String,
    notiz: String,
    notizen: Vec<String>,
    ausgewaehlt: Option<usize>,
    laeuft: bool,
    intervall: u32,
    hinweise: bool,
    status: String,
}

impl App {
    fn new(_cc: &eframe::CreationContext<'_>) -> App {
        // Das Design ist schon angewendet: umgebung::run_native erledigt das.
        App {
            seite: Seite::Uebersicht,
            akzent: theme::accent(None),
            suche: String::new(),
            notiz: String::new(),
            notizen: vec!["Erste Notiz".into(), "Strg+Tab wechselt den Tab der Umgebung".into()],
            ausgewaehlt: None,
            laeuft: false,
            intervall: 10,
            hinweise: true,
            status: "Bereit".into(),
        }
    }

    fn kopfleiste(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if self.laeuft {
                if theme::action_button(ui, "Stoppen", theme::RED).clicked() {
                    self.laeuft = false;
                    self.status = "Gestoppt".into();
                }
            } else if theme::action_button(ui, "Starten", theme::RUNNING).clicked() {
                self.laeuft = true;
                self.status = "Läuft".into();
            }
            if ui.button("Aktualisieren").clicked() {
                self.status = "Aktualisiert".into();
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add(egui::TextEdit::singleline(&mut self.suche).hint_text("Notizen suchen").desired_width(260.0));
            });
        });
    }

    fn seitenleiste(&mut self, ui: &mut egui::Ui) {
        ui.add_space(18.0);
        ui.horizontal(|ui| {
            ui.add_space(6.0);
            ui.label(RichText::new(APP_NAME).size(17.0).strong().color(self.akzent));
        });
        ui.horizontal(|ui| {
            ui.add_space(6.0);
            let wo = if umgebung::eingebettet() { "In der App-Umgebung" } else { "Allein gestartet" };
            ui.label(RichText::new(wo).small().color(theme::TEXT_MUTED));
        });
        ui.add_space(14.0);
        ui.spacing_mut().item_spacing.y = 4.0;
        for (s, name) in [(Seite::Uebersicht, "Übersicht"), (Seite::Notizen, "Notizen"), (Seite::Einstellungen, "Einstellungen")] {
            if theme::nav_item(ui, self.seite == s, name, self.akzent).clicked() {
                self.seite = s;
            }
        }
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.add_space(6.0);
                let farbe = if self.laeuft { theme::RUNNING } else { theme::TEXT_MUTED };
                ui.label(RichText::new(&self.status).small().color(farbe));
            });
        });
    }

    fn uebersicht(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let w = ((ui.available_width() - 3.0 * ui.spacing().item_spacing.x) / 4.0).clamp(120.0, 260.0);
            if theme::wide_button(ui, "Neue Notiz", w).clicked() {
                self.seite = Seite::Notizen;
            }
            if theme::wide_button(ui, "Einstellungen", w).clicked() {
                self.seite = Seite::Einstellungen;
            }
        });
        ui.add_space(14.0);
        theme::section_title(ui, "Zustand", self.akzent);
        egui::Grid::new("zustand").num_columns(2).spacing([24.0, 8.0]).show(ui, |ui| {
            ui.label(RichText::new("Notizen").color(theme::TEXT_MUTED));
            ui.label(self.notizen.len().to_string());
            ui.end_row();
            ui.label(RichText::new("Intervall").color(theme::TEXT_MUTED));
            ui.label(format!("{} min", self.intervall));
            ui.end_row();
            ui.label(RichText::new("SDK").color(theme::TEXT_MUTED));
            ui.label(umgebung::SDK_VERSION.to_string());
            ui.end_row();
        });
        if self.laeuft {
            ui.add_space(12.0);
            ui.add(egui::ProgressBar::new(0.6).fill(theme::PROGRESS).desired_height(4.0).corner_radius(2));
        }
    }

    fn notizen(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let resp = ui.add(egui::TextEdit::singleline(&mut self.notiz).hint_text("Neue Notiz").desired_width(360.0));
            let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if (ui.button("Hinzufügen").clicked() || enter) && !self.notiz.trim().is_empty() {
                self.notizen.push(self.notiz.trim().to_string());
                self.notiz.clear();
                resp.request_focus();
            }
        });
        ui.add_space(10.0);
        let q = self.suche.to_lowercase();
        for (i, n) in self.notizen.iter().enumerate() {
            if !q.is_empty() && !n.to_lowercase().contains(&q) {
                continue;
            }
            if theme::list_row(ui, n, theme::PRESENT, self.ausgewaehlt == Some(i), None, self.akzent).clicked() {
                self.ausgewaehlt = Some(i);
            }
        }
    }

    fn einstellungen(&mut self, ui: &mut egui::Ui) {
        theme::section_title(ui, "Allgemein", self.akzent);
        egui::Grid::new("einstellungen").num_columns(2).spacing([24.0, 10.0]).min_col_width(140.0).show(ui, |ui| {
            ui.label("Intervall");
            ui.add(egui::DragValue::new(&mut self.intervall).range(1..=120).suffix(" min"));
            ui.end_row();
            ui.label("Hinweise");
            ui.checkbox(&mut self.hinweise, "Bei neuen Einträgen melden");
            ui.end_row();
        });
        ui.add_space(16.0);
        if theme::action_button(ui, "Speichern", self.akzent).clicked() {
            self.status = "Gespeichert".into();
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let bar = egui::Frame::new().fill(theme::BAR).inner_margin(egui::Margin::symmetric(10, 6));
        egui::Panel::top("top").frame(bar).show(ui, |ui| self.kopfleiste(ui));
        let side = egui::Frame::new().fill(theme::BG).inner_margin(egui::Margin::symmetric(8, 0));
        egui::Panel::left("nav").frame(side).resizable(false).exact_size(200.0).show(ui, |ui| self.seitenleiste(ui));
        let central = egui::Frame::central_panel(&ui.ctx().global_style()).inner_margin(egui::Margin { left: 20, right: 16, top: 14, bottom: 10 });
        egui::CentralPanel::default().frame(central).show(ui, |ui| {
            let titel = match self.seite {
                Seite::Uebersicht => "Übersicht",
                Seite::Notizen => "Notizen",
                Seite::Einstellungen => "Einstellungen",
            };
            theme::page_title(ui, titel, self.akzent);
            ui.add_space(8.0);
            match self.seite {
                Seite::Uebersicht => self.uebersicht(ui),
                Seite::Notizen => self.notizen(ui),
                Seite::Einstellungen => self.einstellungen(ui),
            }
        });
    }
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_title(APP_NAME).with_inner_size([1100.0, 720.0]).with_min_inner_size([720.0, 480.0]),
        ..Default::default()
    };
    // Statt eframe::run_native: allein gleich, in der Umgebung als Tab
    umgebung::run_native(APP_NAME, options, Box::new(|cc| Ok(Box::new(App::new(cc)))))
}
