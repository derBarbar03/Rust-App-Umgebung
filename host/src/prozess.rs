//! Startet Apps als eigene Prozesse und sammelt ihre Ausgabe.
//! Jede App läuft für sich: stürzt sie ab, läuft die Umgebung weiter.

use crate::fenster::{self, Hwnd, Job};
use crate::katalog::AppEintrag;
use crate::protokoll::protokoll;
use crate::umgebung::{hex, ENV_AKZENT, ENV_HOST};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Letzte Zeilen aus stdout und stderr
pub type Log = Arc<Mutex<VecDeque<String>>>;

const LOG_ZEILEN: usize = 400;

pub struct Prozess {
    kind: Child,
    pub pid: u32,
    pub log: Log,
    pub gestartet: Instant,
    ende: Option<Option<i32>>,
}

/// Was jede App beim Start mitbekommt
pub struct Start<'a> {
    /// Fenster der Umgebung, nur wenn eingebettet wird
    pub host: Option<Hwnd>,
    pub akzent: [u8; 3],
    pub job: Option<&'a Job>,
}

impl Prozess {
    pub fn starten(app: &AppEintrag, s: &Start) -> std::io::Result<Prozess> {
        let mut cmd = Command::new(&app.exe);
        cmd.args(&app.args)
            .env(ENV_AKZENT, hex(s.akzent))
            .env_remove(ENV_HOST)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(dir) = app.exe.parent() {
            cmd.current_dir(dir);
        }
        if let (Some(host), true) = (s.host, app.einbetten) {
            cmd.env(ENV_HOST, host.to_string());
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // Konsolenprogramme, etwa Debug-Builds, ohne schwarzes Fenster
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let mut kind = cmd.spawn()?;
        if let Some(job) = s.job {
            job.zuordnen(&kind);
        }
        let log: Log = Arc::new(Mutex::new(VecDeque::new()));
        if let Some(out) = kind.stdout.take() {
            mitlesen(out, log.clone());
        }
        if let Some(err) = kind.stderr.take() {
            mitlesen(err, log.clone());
        }
        Ok(Prozess { pid: kind.id(), kind, log, gestartet: Instant::now(), ende: None })
    }

    /// Belegter Arbeitsspeicher in Byte: unter Windows der private Speicher wie im Task-Manager,
    /// sonst der residente Speicher
    pub fn speicher(&self) -> Option<u64> {
        #[cfg(windows)]
        {
            use std::os::windows::io::AsRawHandle;
            use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX};
            let mut m: PROCESS_MEMORY_COUNTERS_EX = unsafe { std::mem::zeroed() };
            m.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
            let ok = unsafe { K32GetProcessMemoryInfo(self.kind.as_raw_handle(), &mut m as *mut _ as *mut PROCESS_MEMORY_COUNTERS, m.cb) };
            (ok != 0).then_some(m.PrivateUsage as u64)
        }
        #[cfg(not(windows))]
        {
            let statm = std::fs::read_to_string(format!("/proc/{}/statm", self.pid)).ok()?;
            let seiten: u64 = statm.split_whitespace().nth(1)?.parse().ok()?;
            Some(seiten * 4096)
        }
    }

    /// `Some(code)`, sobald der Prozess beendet ist. Der Code fehlt, wenn er von außen beendet wurde.
    pub fn beendet(&mut self) -> Option<Option<i32>> {
        if self.ende.is_none() {
            if let Ok(Some(status)) = self.kind.try_wait() {
                self.ende = Some(status.code());
            }
        }
        self.ende
    }

    /// Bittet die App, sich zu schließen, und wartet im Hintergrund höchstens `frist`, dann wird sie beendet.
    pub fn schliessen(mut self, fenster: Option<Hwnd>, frist: Duration) -> JoinHandle<()> {
        if self.beendet().is_none() {
            protokoll!("PID {} soll sich schließen · Fenster {fenster:?}", self.pid);
            match fenster {
                Some(f) => fenster::loesen_und_schliessen(f),
                None => fenster::prozess_schliessen(self.pid),
            }
            protokoll!("PID {} gebeten", self.pid);
        }
        std::thread::spawn(move || {
            let ende = Instant::now() + frist;
            loop {
                if !matches!(self.kind.try_wait(), Ok(None)) {
                    protokoll!("PID {} beendet", self.pid);
                    return;
                }
                if Instant::now() >= ende {
                    protokoll!("PID {} reagiert nicht · wird beendet", self.pid);
                    let _ = self.kind.kill();
                    let _ = self.kind.wait();
                    return;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        })
    }

    pub fn log_zeilen(&self) -> Vec<String> {
        self.log.lock().map(|l| l.iter().cloned().collect()).unwrap_or_default()
    }
}

/// Liest eine Ausgabe zeilenweise in den Log. Auch Bytes, die kein UTF-8 sind, kommen an.
fn mitlesen(r: impl Read + Send + 'static, log: Log) {
    std::thread::spawn(move || {
        let mut br = BufReader::new(r);
        let mut buf = Vec::new();
        loop {
            buf.clear();
            match br.read_until(b'\n', &mut buf) {
                Ok(0) | Err(_) => return,
                Ok(_) => {
                    let zeile = String::from_utf8_lossy(&buf).trim_end().to_string();
                    if let Ok(mut l) = log.lock() {
                        l.push_back(zeile);
                        while l.len() > LOG_ZEILEN {
                            l.pop_front();
                        }
                    }
                }
            }
        }
    });
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn skript(name: &str, inhalt: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let d = std::env::temp_dir().join(format!("app-umgebung-prozess-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join(name);
        std::fs::write(&p, inhalt).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p
    }

    fn app(exe: PathBuf) -> AppEintrag {
        AppEintrag { id: "x".into(), name: "X".into(), beschreibung: String::new(), exe, args: vec![], einbetten: true, icon: None, quelle: None }
    }

    #[test]
    fn ausgabe_und_ende() {
        let exe = skript("echo.sh", "#!/bin/sh\necho \"akzent $RUST_APP_UMGEBUNG_AKZENT\"\necho fehler >&2\nexit 3\n");
        let mut p = Prozess::starten(&app(exe), &Start { host: None, akzent: [0xca, 0x50, 0x10], job: None }).unwrap();
        let t = Instant::now();
        while p.beendet().is_none() && t.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(p.beendet(), Some(Some(3)));
        std::thread::sleep(Duration::from_millis(100));
        let log = p.log_zeilen();
        assert!(log.contains(&"akzent #ca5010".to_string()), "{log:?}");
        assert!(log.contains(&"fehler".to_string()), "{log:?}");
    }

    #[test]
    fn schliessen_beendet_haengende_app() {
        let exe = skript("haengt.sh", "#!/bin/sh\ntrap '' TERM\nsleep 30\n");
        let p = Prozess::starten(&app(exe), &Start { host: None, akzent: [0, 0, 0], job: None }).unwrap();
        let t = Instant::now();
        p.schliessen(None, Duration::from_millis(300)).join().unwrap();
        assert!(t.elapsed() < Duration::from_secs(5));
    }
}
