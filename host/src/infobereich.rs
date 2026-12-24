//! Symbol im Infobereich der Taskleiste. Ist es eingeschaltet, schließt das Fenster nicht die Umgebung,
//! sondern versteckt sie: Die Apps arbeiten im Hintergrund weiter. Klick auf das Symbol holt sie zurück.
//! Nur unter Windows.

use eframe::egui;
use std::sync::mpsc::Sender;

/// Was im Infobereich angeklickt wurde
#[derive(Debug, PartialEq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub enum Ereignis {
    Zeigen,
    Beenden,
}

#[cfg(windows)]
pub struct Infobereich {
    symbol: tray_icon::TrayIcon,
}

#[cfg(windows)]
impl Infobereich {
    /// Legt das Symbol an. Klicks kommen über `tx` an und wecken die Umgebung auf, auch wenn sie versteckt ist.
    pub fn neu(tx: Sender<Ereignis>, ctx: egui::Context) -> Result<Infobereich, String> {
        use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
        use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
        let bild = image::load_from_memory(include_bytes!("../assets/icon.png")).map_err(|e| e.to_string())?.into_rgba8();
        let (w, h) = bild.dimensions();
        let icon = Icon::from_rgba(bild.into_raw(), w, h).map_err(|e| e.to_string())?;
        let menu = Menu::new();
        let oeffnen = MenuItem::new("Öffnen", true, None);
        let beenden = MenuItem::new("Beenden", true, None);
        menu.append_items(&[&oeffnen, &PredefinedMenuItem::separator(), &beenden]).map_err(|e| e.to_string())?;
        let symbol = TrayIconBuilder::new()
            .with_icon(icon)
            .with_tooltip("App-Umgebung")
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .build()
            .map_err(|e| e.to_string())?;
        let melde = {
            let ctx = ctx.clone();
            move |tx: &Sender<Ereignis>, e: Ereignis| {
                let _ = tx.send(e);
                ctx.request_repaint();
            }
        };
        {
            let tx = tx.clone();
            let melde = melde.clone();
            TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
                let zeigen = matches!(
                    e,
                    TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } | TrayIconEvent::DoubleClick { .. }
                );
                if zeigen {
                    melde(&tx, Ereignis::Zeigen);
                }
            }));
        }
        let (id_oeffnen, id_beenden) = (oeffnen.id().clone(), beenden.id().clone());
        MenuEvent::set_event_handler(Some(move |e: MenuEvent| {
            if e.id == id_oeffnen {
                melde(&tx, Ereignis::Zeigen);
            } else if e.id == id_beenden {
                melde(&tx, Ereignis::Beenden);
            }
        }));
        Ok(Infobereich { symbol })
    }
}

#[cfg(windows)]
impl Infobereich {
    /// Text beim Darüberfahren. Windows zeigt höchstens 127 Zeichen.
    pub fn hinweis(&self, text: &str) {
        let kurz: String = text.chars().take(127).collect();
        let _ = self.symbol.set_tooltip(Some(kurz));
    }
}

#[cfg(windows)]
impl Drop for Infobereich {
    fn drop(&mut self) {
        tray_icon::TrayIconEvent::set_event_handler(None::<fn(tray_icon::TrayIconEvent)>);
        tray_icon::menu::MenuEvent::set_event_handler(None::<fn(tray_icon::menu::MenuEvent)>);
    }
}

#[cfg(not(windows))]
pub struct Infobereich;

#[cfg(not(windows))]
impl Infobereich {
    pub fn neu(_tx: Sender<Ereignis>, _ctx: egui::Context) -> Result<Infobereich, String> {
        Err("Den Infobereich gibt es nur unter Windows".into())
    }
    pub fn hinweis(&self, _text: &str) {}
}
