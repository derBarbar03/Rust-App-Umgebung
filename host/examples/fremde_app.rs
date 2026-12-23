#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! Prüfling für den Windows-Test: eine App ohne SDK, gestartet mit `eframe::run_native`.
//! So sehen die Apps aus, die noch nicht umgestellt sind.

use eframe::egui;

struct Fremd {
    text: String,
    titel_gesetzt: bool,
}

impl eframe::App for Fremd {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // Eigener Fenstertitel wie bei der Deal-App: Er muss im Tab erscheinen
        if !self.titel_gesetzt {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Title("Fremde App · 3 neu".into()));
            self.titel_gesetzt = true;
        }
        egui::CentralPanel::default().show(ui, |ui| {
            ui.heading("Fremde App ohne SDK");
            ui.label("Gestartet mit eframe::run_native, Rahmen und Taskleiste wie immer.");
            ui.text_edit_singleline(&mut self.text);
        });
    }
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_title("Fremde App").with_inner_size([900.0, 600.0]).with_min_inner_size([800.0, 500.0]),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    eframe::run_native("Fremde App", options, Box::new(|_cc| Ok(Box::new(Fremd { text: "Tippen zum Testen".into(), titel_gesetzt: false }))))
}
