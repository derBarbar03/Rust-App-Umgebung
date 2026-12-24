//! Fenster der Apps: suchen, einbetten, platzieren, schließen.
//! Einbetten gibt es nur unter Windows. Unter Linux laufen Apps in eigenen Fenstern.

use crate::katalog::Bild;
use std::path::Path;

/// Versionsinfos einer exe
#[derive(Default, Debug)]
pub struct ExeInfo {
    pub produkt: Option<String>,
    pub beschreibung: Option<String>,
    /// GitHub-Adresse aus dem Feld `Repository`, das build.rs der Apps setzt
    pub repository: Option<String>,
}

/// Fenster-Handle als Zahl, damit der Rest des Programms keine Windows-Typen braucht
pub type Hwnd = isize;

/// Kennung des systemweiten Tastenkürzels Strg+Alt+Leertaste, als wParam von WM_HOTKEY
#[cfg_attr(not(windows), allow(dead_code))]
pub const KUERZEL_ID: usize = 0x5241;

/// Ergebnis der Prüfung auf eine schon laufende Umgebung
#[derive(PartialEq, Debug)]
pub enum Instanz {
    Erste,
    /// Es läuft schon eine Umgebung mit denselben Einstellungen
    Zweite,
}

/// Name der Sperre für eine Umgebung. Der Ordner der Einstellungen gehört dazu, damit Tests mit
/// eigenem Ordner nebeneinander laufen. FNV-1a, damit alte und neue Versionen denselben Namen bilden.
pub fn sperr_name(konfig: &Path) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in konfig.to_string_lossy().to_lowercase().bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("Local\\RustAppUmgebung-{h:016x}")
}

#[cfg(windows)]
pub use win::*;

#[cfg(not(windows))]
pub use andere::*;

#[cfg(windows)]
mod win {
    use super::*;
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::{null, null_mut};
    use windows_sys::core::BOOL;
    use windows_sys::Win32::Foundation::{HANDLE, HWND, LPARAM, RECT};
    use windows_sys::Win32::Graphics::Gdi::{
        DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
    };
    use windows_sys::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK,
    };
    use windows_sys::Win32::UI::HiDpi::{SetThreadDpiHostingBehavior, DPI_HOSTING_BEHAVIOR_MIXED};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    /// Apps werden als Tab eingebettet
    pub const EINBETTEN: bool = true;

    fn h(x: Hwnd) -> HWND {
        x as HWND
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn wide_pfad(p: &Path) -> Vec<u16> {
        p.as_os_str().encode_wide().chain(std::iter::once(0)).collect()
    }

    /// Vor dem Erstellen des Hauptfensters aufrufen: erlaubt Kindfenster mit anderer DPI-Einstellung.
    pub fn host_vorbereiten() {
        unsafe { SetThreadDpiHostingBehavior(DPI_HOSTING_BEHAVIOR_MIXED) };
    }

    /// Nummer der Fensternachricht, mit der Apps Befehle schicken
    pub fn befehl_nachricht() -> u32 {
        unsafe { RegisterWindowMessageW(wide(crate::umgebung::BEFEHL_NACHRICHT).as_ptr()) }
    }

    struct Suche {
        pid: u32,
        best: HWND,
        flaeche: i64,
    }

    /// Hilfsfenster, die sichtbar sind, aber nie gezeigt werden. winit legt pro Prozess eines an,
    /// sichtbar, durchsichtig und ohne Taskleiste, um Nachrichten zu empfangen.
    fn hilfsfenster(hwnd: HWND) -> bool {
        let ex = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
        if ex & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE) != 0 || ex & (WS_EX_LAYERED | WS_EX_TRANSPARENT) == (WS_EX_LAYERED | WS_EX_TRANSPARENT) {
            return true;
        }
        let mut klasse = [0u16; 64];
        let n = unsafe { GetClassNameW(hwnd, klasse.as_mut_ptr(), klasse.len() as i32) };
        String::from_utf16_lossy(&klasse[..n.max(0) as usize]) == "Winit Thread Event Target"
    }

    unsafe extern "system" fn suchen_cb(hwnd: HWND, l: LPARAM) -> BOOL {
        let s = unsafe { &mut *(l as *mut Suche) };
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        if pid != s.pid || unsafe { IsWindowVisible(hwnd) } == 0 || !unsafe { GetWindow(hwnd, GW_OWNER) }.is_null() || hilfsfenster(hwnd) {
            return 1;
        }
        let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        unsafe { GetWindowRect(hwnd, &mut r) };
        let flaeche = (r.right - r.left) as i64 * (r.bottom - r.top) as i64;
        if flaeche > s.flaeche {
            s.best = hwnd;
            s.flaeche = flaeche;
        }
        1
    }

    /// Größtes sichtbares Hauptfenster des Prozesses, ohne Hilfsfenster
    pub fn fenster_suchen(pid: u32) -> Option<Hwnd> {
        let mut s = Suche { pid, best: null_mut(), flaeche: 0 };
        unsafe { EnumWindows(Some(suchen_cb), &mut s as *mut Suche as LPARAM) };
        (!s.best.is_null()).then_some(s.best as Hwnd)
    }

    /// Macht das Fenster der App zum rahmenlosen Kindfenster der Umgebung.
    pub fn einbetten(host: Hwnd, kind: Hwnd) -> bool {
        unsafe {
            let style = GetWindowLongPtrW(h(kind), GWL_STYLE) as u32;
            let rahmen = WS_POPUP | WS_CAPTION | WS_THICKFRAME | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_MAXIMIZE | WS_MINIMIZE;
            SetWindowLongPtrW(h(kind), GWL_STYLE, ((style & !rahmen) | WS_CHILD | WS_CLIPSIBLINGS | WS_CLIPCHILDREN) as isize);
            let ex = GetWindowLongPtrW(h(kind), GWL_EXSTYLE) as u32;
            let weg = WS_EX_APPWINDOW | WS_EX_WINDOWEDGE | WS_EX_CLIENTEDGE | WS_EX_DLGMODALFRAME | WS_EX_TOOLWINDOW;
            SetWindowLongPtrW(h(kind), GWL_EXSTYLE, ((ex & !weg) | WS_EX_NOPARENTNOTIFY) as isize);
            SetParent(h(kind), h(host));
            SetWindowPos(h(kind), HWND_TOP, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_FRAMECHANGED | SWP_NOACTIVATE | SWP_SHOWWINDOW);
        }
        ist_eingebettet(host, kind)
    }

    /// Hängt das Fenster noch als Kind an der Umgebung? winit setzt den Stil bei manchen Änderungen neu.
    pub fn ist_eingebettet(host: Hwnd, kind: Hwnd) -> bool {
        unsafe {
            GetAncestor(h(kind), GA_PARENT) == h(host) && (GetWindowLongPtrW(h(kind), GWL_STYLE) as u32) & WS_CHILD != 0
        }
    }

    /// Position und Größe in Pixeln, relativ zur Fläche der Umgebung
    pub fn platzieren(kind: Hwnd, r: [i32; 4]) {
        unsafe { SetWindowPos(h(kind), null_mut(), r[0], r[1], r[2], r[3], SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS | SWP_SHOWWINDOW) };
    }

    /// Löst das Fenster aus der Umgebung als eigenes Fenster mit Rahmen, etwas versetzt über der alten Stelle.
    pub fn loesen(kind: Hwnd) -> bool {
        unsafe {
            if IsWindow(h(kind)) == 0 {
                return false;
            }
            let mut r: RECT = std::mem::zeroed();
            GetWindowRect(h(kind), &mut r);
            SetParent(h(kind), null_mut());
            let style = GetWindowLongPtrW(h(kind), GWL_STYLE) as u32;
            SetWindowLongPtrW(h(kind), GWL_STYLE, ((style & !(WS_CHILD | WS_POPUP)) | WS_OVERLAPPEDWINDOW) as isize);
            let ex = GetWindowLongPtrW(h(kind), GWL_EXSTYLE) as u32;
            SetWindowLongPtrW(h(kind), GWL_EXSTYLE, ((ex & !(WS_EX_TOOLWINDOW | WS_EX_NOPARENTNOTIFY)) | WS_EX_APPWINDOW) as isize);
            let (b, hh) = ((r.right - r.left).max(400), (r.bottom - r.top).max(300));
            SetWindowPos(h(kind), HWND_TOP, r.left + 40, r.top + 40, b, hh, SWP_FRAMECHANGED | SWP_SHOWWINDOW);
            SetForegroundWindow(h(kind));
            GetWindowLongPtrW(h(kind), GWL_STYLE) as u32 & WS_CHILD == 0
        }
    }

    /// Holt ein eigenes Fenster einer App nach vorn
    pub fn nach_vorn(kind: Hwnd) {
        unsafe {
            if IsIconic(h(kind)) != 0 {
                ShowWindow(h(kind), SW_RESTORE);
            }
            SetForegroundWindow(h(kind));
        }
    }

    /// Löst das Fenster aus der Umgebung, schiebt es aus dem Bild und bittet die App, sich zu schließen.
    /// Gelöst, damit die App beim Beenden nicht auf die Umgebung wartet.
    pub fn loesen_und_schliessen(kind: Hwnd) {
        unsafe {
            if IsWindow(h(kind)) == 0 {
                return;
            }
            SetParent(h(kind), null_mut());
            let style = GetWindowLongPtrW(h(kind), GWL_STYLE) as u32;
            SetWindowLongPtrW(h(kind), GWL_STYLE, ((style & !WS_CHILD) | WS_POPUP) as isize);
            let ex = GetWindowLongPtrW(h(kind), GWL_EXSTYLE) as u32;
            SetWindowLongPtrW(h(kind), GWL_EXSTYLE, (ex | WS_EX_TOOLWINDOW) as isize);
            SetWindowPos(h(kind), null_mut(), -32000, -32000, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
            PostMessageW(h(kind), WM_CLOSE, 0, 0);
        }
    }

    /// App ohne eingebettetes Fenster sanft beenden: Hauptfenster suchen und schließen
    pub fn prozess_schliessen(pid: u32) {
        if let Some(f) = fenster_suchen(pid) {
            unsafe { PostMessageW(h(f), WM_CLOSE, 0, 0) };
        }
    }

    pub fn existiert(kind: Hwnd) -> bool {
        unsafe { IsWindow(h(kind)) != 0 }
    }

    /// Fenstertitel. GetWindowTextW liefert bei Kindfenstern anderer Prozesse nichts,
    /// InternalGetWindowText liest den Titel ohne Nachricht an die App, hängt also nie.
    pub fn titel(kind: Hwnd) -> String {
        let mut buf = [0u16; 512];
        let len = unsafe { InternalGetWindowText(h(kind), buf.as_mut_ptr(), buf.len() as i32) };
        String::from_utf16_lossy(&buf[..len.clamp(0, buf.len() as i32) as usize])
    }

    /// Reagiert das Fenster seit einigen Sekunden nicht mehr auf Nachrichten? Fragt nur Windows, hängt also nie selbst.
    pub fn haengt(kind: Hwnd) -> bool {
        unsafe { windows_sys::Win32::UI::WindowsAndMessaging::IsHungAppWindow(h(kind)) != 0 }
    }

    /// Tastaturfokus an die App, wenn ihn gerade die Umgebung selbst hat.
    /// Windows gibt beim Aktivieren der Umgebung den Fokus an deren Fenster, die App soll ihn haben.
    pub fn fokus_weitergeben(host: Hwnd, kind: Hwnd) {
        unsafe {
            if GetFocus() == h(host) {
                SetFocus(h(kind));
            }
        }
    }

    pub fn fokus_setzen(kind: Hwnd) {
        unsafe { SetFocus(h(kind)) };
    }

    /// Produktname, Beschreibung und Repository aus den Versionsinfos der exe
    pub fn exe_info(exe: &Path) -> ExeInfo {
        let p = wide_pfad(exe);
        unsafe {
            let groesse = GetFileVersionInfoSizeW(p.as_ptr(), null_mut());
            if groesse == 0 {
                return ExeInfo::default();
            }
            let mut buf = vec![0u8; groesse as usize];
            if GetFileVersionInfoW(p.as_ptr(), 0, groesse, buf.as_mut_ptr().cast()) == 0 {
                return ExeInfo::default();
            }
            let mut sprachen: Vec<(u16, u16)> = Vec::new();
            let mut ptr: *mut c_void = null_mut();
            let mut len = 0u32;
            if VerQueryValueW(buf.as_ptr().cast(), wide("\\VarFileInfo\\Translation").as_ptr(), &mut ptr, &mut len) != 0 && !ptr.is_null() {
                let paare = std::slice::from_raw_parts(ptr as *const u16, (len / 2) as usize);
                sprachen.extend(paare.chunks_exact(2).map(|c| (c[0], c[1])));
            }
            sprachen.extend([(0x0409, 0x04b0), (0x0409, 0x04e4), (0x0407, 0x04b0), (0x0407, 0x04e4), (0, 0x04b0)]);
            let wert = |schluessel: &str| -> Option<String> {
                for (l, c) in &sprachen {
                    let q = wide(&format!("\\StringFileInfo\\{l:04x}{c:04x}\\{schluessel}"));
                    let mut ptr: *mut c_void = null_mut();
                    let mut len = 0u32;
                    if VerQueryValueW(buf.as_ptr().cast(), q.as_ptr(), &mut ptr, &mut len) != 0 && !ptr.is_null() && len > 0 {
                        let s = std::slice::from_raw_parts(ptr as *const u16, len as usize);
                        let s = String::from_utf16_lossy(s).trim_end_matches('\0').trim().to_string();
                        if !s.is_empty() {
                            return Some(s);
                        }
                    }
                }
                None
            };
            ExeInfo { produkt: wert("ProductName"), beschreibung: wert("FileDescription"), repository: wert("Repository") }
        }
    }

    /// Verschlüsselt Daten für den angemeldeten Windows-Nutzer (DPAPI)
    pub fn schuetzen(daten: &[u8]) -> Option<Vec<u8>> {
        dpapi(daten, true)
    }

    pub fn entschuetzen(daten: &[u8]) -> Option<Vec<u8>> {
        dpapi(daten, false)
    }

    fn dpapi(daten: &[u8], verschluesseln: bool) -> Option<Vec<u8>> {
        use windows_sys::Win32::Foundation::LocalFree;
        use windows_sys::Win32::Security::Cryptography::{CryptProtectData, CryptUnprotectData, CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN};
        let ein = CRYPT_INTEGER_BLOB { cbData: daten.len() as u32, pbData: daten.as_ptr() as *mut u8 };
        let mut aus = CRYPT_INTEGER_BLOB { cbData: 0, pbData: null_mut() };
        let ok = unsafe {
            if verschluesseln {
                CryptProtectData(&ein, null(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut aus)
            } else {
                CryptUnprotectData(&ein, null_mut(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut aus)
            }
        };
        if ok == 0 || aus.pbData.is_null() {
            return None;
        }
        let v = unsafe { std::slice::from_raw_parts(aus.pbData, aus.cbData as usize).to_vec() };
        unsafe { LocalFree(aus.pbData.cast()) };
        Some(v)
    }

    /// Programmsymbol der exe in 64 px
    pub fn exe_icon(exe: &Path) -> Option<Bild> {
        let p = wide_pfad(exe);
        unsafe {
            let mut icon: HICON = null_mut();
            let mut id = 0u32;
            let n = PrivateExtractIconsW(p.as_ptr(), 0, 64, 64, &mut icon, &mut id, 1, 0);
            if n == 0 || n == u32::MAX || icon.is_null() {
                return None;
            }
            let bild = icon_bild(icon);
            DestroyIcon(icon);
            bild
        }
    }

    unsafe fn icon_bild(icon: HICON) -> Option<Bild> {
        let mut info: ICONINFO = unsafe { std::mem::zeroed() };
        if unsafe { GetIconInfo(icon, &mut info) } == 0 {
            return None;
        }
        let ergebnis = (|| {
            if info.hbmColor.is_null() {
                return None;
            }
            let mut bm: BITMAP = unsafe { std::mem::zeroed() };
            if unsafe { GetObjectW(info.hbmColor, std::mem::size_of::<BITMAP>() as i32, (&mut bm as *mut BITMAP).cast()) } == 0 {
                return None;
            }
            let (w, hh) = (bm.bmWidth.max(1) as usize, bm.bmHeight.unsigned_abs().max(1) as usize);
            let farbe = unsafe { dib_lesen(info.hbmColor, w, hh)? };
            let mut rgba = Vec::with_capacity(w * hh * 4);
            let hat_alpha = farbe.chunks_exact(4).any(|p| p[3] != 0);
            let maske = if hat_alpha || info.hbmMask.is_null() { None } else { unsafe { dib_lesen(info.hbmMask, w, hh) } };
            for (i, p) in farbe.chunks_exact(4).enumerate() {
                let a = match (&maske, hat_alpha) {
                    (_, true) => p[3],
                    (Some(m), false) => if m[i * 4] == 0 { 255 } else { 0 },
                    (None, false) => 255,
                };
                rgba.extend_from_slice(&[p[2], p[1], p[0], a]);
            }
            Some(Bild { breite: w, hoehe: hh, rgba })
        })();
        unsafe {
            if !info.hbmColor.is_null() {
                DeleteObject(info.hbmColor);
            }
            if !info.hbmMask.is_null() {
                DeleteObject(info.hbmMask);
            }
        }
        ergebnis
    }

    /// Bitmap als 32-Bit BGRA, Zeilen von oben nach unten
    unsafe fn dib_lesen(bmp: windows_sys::Win32::Graphics::Gdi::HBITMAP, w: usize, hh: usize) -> Option<Vec<u8>> {
        let mut bmi: BITMAPINFO = unsafe { std::mem::zeroed() };
        bmi.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w as i32,
            biHeight: -(hh as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            biSizeImage: 0,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        };
        let mut px = vec![0u8; w * hh * 4];
        let dc = unsafe { GetDC(null_mut()) };
        let zeilen = unsafe { GetDIBits(dc, bmp, 0, hh as u32, px.as_mut_ptr().cast(), &mut bmi, DIB_RGB_COLORS) };
        unsafe { ReleaseDC(null_mut(), dc) };
        (zeilen > 0).then_some(px)
    }

    /// Job-Objekt: Stürzt die Umgebung ab, beendet Windows die Apps mit.
    /// Programme, die eine App startet, etwa der Browser für einen Link, gehören nicht dazu.
    pub struct Job(HANDLE);

    impl Job {
        pub fn neu() -> Option<Job> {
            unsafe {
                let job = CreateJobObjectW(null(), null());
                if job.is_null() {
                    return None;
                }
                let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK;
                let ok = SetInformationJobObject(
                    job,
                    JobObjectExtendedLimitInformation,
                    (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                );
                (ok != 0).then_some(Job(job))
            }
        }

        pub fn zuordnen(&self, kind: &std::process::Child) {
            use std::os::windows::io::AsRawHandle;
            unsafe { AssignProcessToJobObject(self.0, kind.as_raw_handle() as HANDLE) };
        }
    }

    pub fn ordner_oeffnen(p: &Path) {
        let _ = std::process::Command::new("explorer").arg(p).spawn();
    }

    /// Explorer öffnen und die Datei darin markieren
    pub fn im_ordner_zeigen(p: &Path) {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("explorer").raw_arg(format!("/select,\"{}\"", p.display())).spawn();
    }

    /// Datei oder Ordner in den Papierkorb legen, wiederherstellbar
    pub fn papierkorb(p: &Path) -> Result<(), String> {
        use windows_sys::Win32::UI::Shell::{SHFileOperationW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FO_DELETE, SHFILEOPSTRUCTW};
        // pFrom endet mit zwei Nullen
        let mut von: Vec<u16> = p.as_os_str().encode_wide().collect();
        von.extend([0, 0]);
        let mut op: SHFILEOPSTRUCTW = unsafe { std::mem::zeroed() };
        op.wFunc = FO_DELETE;
        op.pFrom = von.as_ptr();
        op.fFlags = (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI) as u16;
        let r = unsafe { SHFileOperationW(&mut op) };
        if r == 0 && op.fAnyOperationsAborted == 0 {
            Ok(())
        } else {
            Err(format!("Papierkorb-Fehler {r}"))
        }
    }

    /// Sperre für eine einzige Umgebung. `warten`: nach einem Update auf das Ende der alten Version warten.
    /// Die Sperre bleibt bis zum Ende des Prozesses bestehen.
    pub fn instanz_pruefen(name: &str, warten: bool) -> Instanz {
        use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, WAIT_ABANDONED, WAIT_OBJECT_0};
        use windows_sys::Win32::System::Threading::{CreateMutexW, WaitForSingleObject};
        let n = wide(name);
        unsafe {
            let h = CreateMutexW(null(), 1, n.as_ptr());
            if h.is_null() {
                return Instanz::Erste;
            }
            if GetLastError() != ERROR_ALREADY_EXISTS {
                return Instanz::Erste;
            }
            if warten {
                let r = WaitForSingleObject(h, 20_000);
                if r == WAIT_OBJECT_0 || r == WAIT_ABANDONED {
                    return Instanz::Erste;
                }
            }
            Instanz::Zweite
        }
    }

    /// Holt die laufende Umgebung nach vorn: Sie darf in den Vordergrund und bekommt den Befehl dazu.
    /// Strg+Alt+Leertaste systemweit an das Fenster binden (`an`) oder lösen. `false`, wenn ein anderes Programm es belegt.
    pub fn kuerzel_setzen(host: Hwnd, an: bool) -> bool {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, VK_SPACE};
        unsafe {
            UnregisterHotKey(h(host), super::KUERZEL_ID as i32);
            !an || RegisterHotKey(h(host), super::KUERZEL_ID as i32, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, VK_SPACE as u32) != 0
        }
    }

    /// Ist das Fenster gerade vorn? Auch wahr, wenn eine eingebettete App den Fokus hat.
    pub fn im_vordergrund(host: Hwnd) -> bool {
        unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow() == h(host) }
    }

    pub fn andere_zeigen(host: Hwnd, befehl: usize) -> bool {
        unsafe {
            if IsWindow(h(host)) == 0 {
                return false;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(h(host), &mut pid);
            AllowSetForegroundWindow(pid);
            PostMessageW(h(host), befehl_nachricht(), befehl, 0) != 0
        }
    }

    const RUN: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
    const RUN_NAME: &str = "App-Umgebung";

    /// Eintrag zum Start mit Windows setzen oder entfernen
    pub fn autostart_setzen(an: bool, befehl: &str) -> Result<(), String> {
        use windows_sys::Win32::System::Registry::{RegDeleteKeyValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ};
        let (k, n) = (wide(RUN), wide(RUN_NAME));
        let r = unsafe {
            if an {
                let wert = wide(befehl);
                RegSetKeyValueW(HKEY_CURRENT_USER, k.as_ptr(), n.as_ptr(), REG_SZ, wert.as_ptr().cast(), (wert.len() * 2) as u32)
            } else {
                match RegDeleteKeyValueW(HKEY_CURRENT_USER, k.as_ptr(), n.as_ptr()) {
                    2 => 0, // gab es nicht
                    r => r,
                }
            }
        };
        if r == 0 {
            Ok(())
        } else {
            Err(format!("Registry-Fehler {r}"))
        }
    }

    /// Befehl, mit dem Windows die Umgebung beim Anmelden startet, falls eingetragen
    pub fn autostart_befehl() -> Option<String> {
        use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ};
        let (k, n) = (wide(RUN), wide(RUN_NAME));
        let mut buf = vec![0u16; 1024];
        let mut len = (buf.len() * 2) as u32;
        let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, k.as_ptr(), n.as_ptr(), RRF_RT_REG_SZ, null_mut(), buf.as_mut_ptr().cast(), &mut len) };
        if r != 0 {
            return None;
        }
        let zeichen = (len as usize / 2).saturating_sub(1).min(buf.len());
        Some(String::from_utf16_lossy(&buf[..zeichen]))
    }
}

#[cfg(not(windows))]
mod andere {
    use super::*;

    pub const EINBETTEN: bool = false;

    pub fn host_vorbereiten() {}
    pub fn fenster_suchen(_pid: u32) -> Option<Hwnd> {
        None
    }
    pub fn einbetten(_host: Hwnd, _kind: Hwnd) -> bool {
        false
    }
    pub fn ist_eingebettet(_host: Hwnd, _kind: Hwnd) -> bool {
        false
    }
    pub fn platzieren(_kind: Hwnd, _r: [i32; 4]) {}
    pub fn loesen_und_schliessen(_kind: Hwnd) {}
    pub fn loesen(_kind: Hwnd) -> bool {
        false
    }
    pub fn nach_vorn(_kind: Hwnd) {}
    pub fn existiert(_kind: Hwnd) -> bool {
        false
    }
    pub fn titel(_kind: Hwnd) -> String {
        String::new()
    }
    pub fn fokus_weitergeben(_host: Hwnd, _kind: Hwnd) {}
    pub fn fokus_setzen(_kind: Hwnd) {}
    pub fn exe_info(_exe: &Path) -> ExeInfo {
        ExeInfo::default()
    }

    /// Unter Linux nur zum Entwickeln: keine Verschlüsselung
    pub fn schuetzen(daten: &[u8]) -> Option<Vec<u8>> {
        Some(daten.to_vec())
    }

    pub fn entschuetzen(daten: &[u8]) -> Option<Vec<u8>> {
        Some(daten.to_vec())
    }
    pub fn exe_icon(_exe: &Path) -> Option<Bild> {
        None
    }

    /// Sanft beenden mit SIGTERM
    pub fn prozess_schliessen(pid: u32) {
        let _ = std::process::Command::new("kill").arg("-TERM").arg(pid.to_string()).status();
    }

    pub struct Job;

    impl Job {
        pub fn neu() -> Option<Job> {
            None
        }
        pub fn zuordnen(&self, _kind: &std::process::Child) {}
    }

    pub fn ordner_oeffnen(p: &Path) {
        let _ = std::process::Command::new("xdg-open").arg(p).spawn();
    }

    pub fn im_ordner_zeigen(p: &Path) {
        if let Some(d) = p.parent() {
            ordner_oeffnen(d);
        }
    }

    pub fn papierkorb(_p: &Path) -> Result<(), String> {
        Err("Den Papierkorb gibt es hier nur unter Windows".into())
    }

    pub fn instanz_pruefen(_name: &str, _warten: bool) -> Instanz {
        Instanz::Erste
    }
    pub fn kuerzel_setzen(_host: Hwnd, _an: bool) -> bool {
        false
    }
    pub fn haengt(_kind: Hwnd) -> bool {
        false
    }
    pub fn im_vordergrund(_host: Hwnd) -> bool {
        false
    }
    pub fn andere_zeigen(_host: Hwnd, _befehl: usize) -> bool {
        false
    }
    pub fn autostart_setzen(_an: bool, _befehl: &str) -> Result<(), String> {
        Err("Start mit Windows gibt es nur unter Windows".into())
    }
    pub fn autostart_befehl() -> Option<String> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Unter Windows: Datei und Ordner landen im Papierkorb
    #[cfg(windows)]
    #[test]
    fn in_den_papierkorb() {
        let d = std::env::temp_dir().join(format!("app-umgebung-papierkorb-{}", std::process::id()));
        std::fs::create_dir_all(d.join("App")).unwrap();
        std::fs::write(d.join("App").join("app.exe"), "x").unwrap();
        std::fs::write(d.join("einzeln.exe"), "x").unwrap();
        papierkorb(&d.join("einzeln.exe")).unwrap();
        papierkorb(&d.join("App")).unwrap();
        assert!(!d.join("einzeln.exe").exists());
        assert!(!d.join("App").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn sperr_name_bleibt_gleich() {
        // Alte und neue Version müssen denselben Namen bilden, sonst wartet ein Update nicht auf die alte
        let a = sperr_name(Path::new("C:\\Users\\X\\AppData\\Roaming\\Rust-App-Umgebung"));
        let b = sperr_name(Path::new("c:\\users\\x\\appdata\\roaming\\rust-app-umgebung"));
        assert_eq!(a, b);
        assert!(a.starts_with("Local\\RustAppUmgebung-"));
        assert_ne!(a, sperr_name(Path::new("D:\\anders")));
        assert_eq!(sperr_name(Path::new("")), "Local\\RustAppUmgebung-cbf29ce484222325");
    }
}
