//! Muster: Windows-Benachrichtigung, ein Klick öffnet einen Link im Browser.
//! Cargo.toml: [target.'cfg(windows)'.dependencies] notify-rust = "4", dazu open = "5".
//! Aufruf aus einem Hintergrund-Thread, etwa wenn ein neuer Treffer gefunden ist.

/// Zeigt die Meldung. `true`, wenn Windows sie angenommen hat.
#[cfg(windows)]
pub fn melden(app: &str, kopf: &str, text: &str, link: &str) -> bool {
    match notify_rust::Notification::new().appname(app).summary(kopf).body(text).show() {
        Ok(handle) => {
            let link = link.to_string();
            // Wartet auf Klick, Schließen oder Ablauf der Meldung, dann endet der Faden
            std::thread::spawn(move || {
                let _ = handle.wait_for_response(move |r: &notify_rust::NotificationResponse| {
                    if matches!(r, notify_rust::NotificationResponse::Default) {
                        let _ = open::that(&link);
                    }
                });
            });
            true
        }
        Err(_) => false,
    }
}

#[cfg(not(windows))]
pub fn melden(_app: &str, _kopf: &str, _text: &str, _link: &str) -> bool {
    false
}
