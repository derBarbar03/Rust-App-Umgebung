# Prüft das Einbetten unter echtem Windows: Umgebung mit zwei Apps starten,
# Kindfenster, Tab-Wechsel per App-Nachricht, Tab-Titel und sauberes Beenden kontrollieren.
# Ergebnisse und Protokoll erscheinen als Hinweise im Lauf, Bildschirmfotos als Artefakt.
param(
    [Parameter(Mandatory)] [string] $Bin,
    [Parameter(Mandatory)] [string] $Mesa,
    [Parameter(Mandatory)] [string] $Ausgabe
)
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Drawing, System.Windows.Forms
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class W {
    public delegate bool EnumProc(IntPtr h, IntPtr l);
    [DllImport("user32.dll")] public static extern bool EnumChildWindows(IntPtr p, EnumProc cb, IntPtr l);
    [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc cb, IntPtr l);
    // Sichtbares Hauptfenster eines Prozesses mit Titelleiste, ohne die Hilfsfenster von winit
    public static IntPtr FensterMitTitel(uint pid) {
        IntPtr treffer = IntPtr.Zero;
        EnumWindows((h, l) => {
            uint p; GetWindowThreadProcessId(h, out p);
            if (p == pid && IsWindowVisible(h) && (GetWindowLong(h, -16) & 0x00C00000) == 0x00C00000) { treffer = h; return false; }
            return true;
        }, IntPtr.Zero);
        return treffer;
    }
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll")] public static extern IntPtr GetAncestor(IntPtr h, uint f);
    [DllImport("user32.dll")] public static extern int GetWindowLong(IntPtr h, int i);
    [DllImport("user32.dll")] public static extern uint RegisterWindowMessage(string s);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, UIntPtr w, IntPtr l);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);
    // Strg+Alt+Leertaste drücken und loslassen
    public static void Kuerzel() {
        keybd_event(0x11, 0, 0, UIntPtr.Zero); keybd_event(0x12, 0, 0, UIntPtr.Zero); keybd_event(0x20, 0, 0, UIntPtr.Zero);
        keybd_event(0x20, 0, 2, UIntPtr.Zero); keybd_event(0x12, 0, 2, UIntPtr.Zero); keybd_event(0x11, 0, 2, UIntPtr.Zero);
    }
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int InternalGetWindowText(IntPtr h, System.Text.StringBuilder s, int n);
    public static string Titel(IntPtr h) { var s = new System.Text.StringBuilder(512); InternalGetWindowText(h, s, 512); return s.ToString(); }
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
    public static IntPtr KindVon(IntPtr eltern, uint pid) {
        IntPtr treffer = IntPtr.Zero;
        EnumChildWindows(eltern, (h, l) => {
            uint p; GetWindowThreadProcessId(h, out p);
            if (p == pid && GetAncestor(h, 1) == eltern) { treffer = h; return false; }
            return true;
        }, IntPtr.Zero);
        return treffer;
    }
}
"@

$bericht = New-Object System.Collections.Generic.List[string]
$fehler = 0
function Pruefe([bool] $ok, [string] $text) {
    if ($ok) { $bericht.Add("OK      $text") } else { $bericht.Add("FEHLER  $text"); $script:fehler++ }
}
function Melde([string] $titel, [string] $text) {
    if (-not $text) { $text = "leer" }
    $text = $text -replace '%', '%25' -replace "`r", '' -replace "`n", '%0A'
    Write-Output "::notice title=$titel::$text"
}
function Bild([string] $name) {
    try {
        $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
        $bmp = New-Object System.Drawing.Bitmap $b.Width, $b.Height
        $g = [System.Drawing.Graphics]::FromImage($bmp)
        $g.CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size)
        $bmp.Save((Join-Path $Ausgabe "$name.png"))
        $g.Dispose(); $bmp.Dispose()
    } catch { $bericht.Add("Bild $name nicht möglich: $_") }
}
function Rechteck([IntPtr] $h) { $r = New-Object W+RECT; [void][W]::GetWindowRect($h, [ref]$r); $r }
function Prozesse {
    $zeilen = foreach ($n in @("app-umgebung", "vorlage-app", "fremde_app")) {
        foreach ($p in @(Get-Process $n -ErrorAction SilentlyContinue)) {
            "$n PID $($p.Id) · antwortet $($p.Responding) · Fenster $($p.MainWindowHandle) · Titel '$($p.MainWindowTitle)'"
        }
    }
    ($zeilen -join "`n")
}

# Aufbau: Umgebung, App mit SDK, App ohne SDK. Mesa liefert OpenGL ohne Grafikkarte.
$t = Join-Path $env:RUNNER_TEMP "umgebung-test"
Remove-Item $t -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force "$t\apps\Vorlage", "$t\apps\Fremd", "$t\konfig", $Ausgabe | Out-Null
Copy-Item "$Bin\app-umgebung.exe" $t
Copy-Item "$Bin\vorlage-app.exe" "$t\apps\Vorlage"
Copy-Item "$Bin\examples\fremde_app.exe" "$t\apps\Fremd"
foreach ($d in @($t, "$t\apps\Vorlage", "$t\apps\Fremd")) { Copy-Item "$Mesa\*.dll" $d }
$env:GALLIUM_DRIVER = "llvmpipe"

$host_p = $null
try {
    # 1. Jede App allein: Läuft OpenGL auf dem Runner?
    foreach ($a in @(@("Vorlage", "$t\apps\Vorlage\vorlage-app.exe"), @("Fremd", "$t\apps\Fremd\fremde_app.exe"))) {
        $p = Start-Process $a[1] -PassThru -RedirectStandardError "$t\$($a[0])-allein.txt"
        Start-Sleep -Seconds 6
        $p.Refresh()
        Pruefe ((-not $p.HasExited) -and $p.MainWindowHandle -ne [IntPtr]::Zero) "$($a[0]) läuft allein · Fenster $($p.MainWindowHandle)"
        if ($a[0] -eq "Vorlage") { Bild "0-vorlage-allein" }
        if (-not $p.HasExited) { [void]$p.CloseMainWindow(); if (-not $p.WaitForExit(8000)) { $p.Kill() } }
        $err = Get-Content "$t\$($a[0])-allein.txt" -Raw -ErrorAction SilentlyContinue
        if ($err) { Melde "$($a[0]) allein stderr" $err }
    }

    # 2. Umgebung mit beiden Apps als offene Tabs
    [IO.File]::WriteAllText("$t\konfig\einstellungen.json", '{"offene_tabs":["vorlage/vorlage-app.exe","fremd/fremde_app.exe"],"aktiver_tab":"vorlage/vorlage-app.exe","updates_beim_start":false,"infobereich":true,"kuerzel":true}')
    $env:APP_UMGEBUNG_ORDNER = "$t\apps"
    $env:APP_UMGEBUNG_KONFIG = "$t\konfig"
    $host_p = Start-Process "$t\app-umgebung.exe" -PassThru -RedirectStandardError "$t\umgebung-err.txt" -RedirectStandardOutput "$t\umgebung-out.txt"
    $hwnd = [IntPtr]::Zero
    for ($i = 0; $i -lt 60 -and $hwnd -eq [IntPtr]::Zero; $i++) {
        Start-Sleep -Milliseconds 500
        $host_p.Refresh()
        if ($host_p.HasExited) { break }
        $hwnd = $host_p.MainWindowHandle
    }
    Pruefe ($hwnd -ne [IntPtr]::Zero) "Umgebung hat ein Fenster"
    if ($hwnd -eq [IntPtr]::Zero) { Bild "1-kein-fenster"; throw "kein Fenster" }

    $kinder = @{}
    for ($i = 0; $i -lt 60 -and $kinder.Count -lt 2; $i++) {
        Start-Sleep -Milliseconds 500
        foreach ($name in @("vorlage-app", "fremde_app")) {
            $p = Get-Process $name -ErrorAction SilentlyContinue | Select-Object -First 1
            if ($p) {
                $k = [W]::KindVon($hwnd, [uint32]$p.Id)
                if ($k -ne [IntPtr]::Zero) { $kinder[$name] = $k }
            }
        }
    }
    Start-Sleep -Seconds 2
    Bild "1-vorlage"
    Melde "Prozesse nach dem Start" (Prozesse)
    $host_p.Refresh()
    Pruefe $host_p.Responding "Umgebung antwortet"
    foreach ($name in @("vorlage-app", "fremde_app")) {
        Pruefe ($kinder.ContainsKey($name)) "$name ist eingebettet"
        if ($kinder.ContainsKey($name)) {
            $stil = [W]::GetWindowLong($kinder[$name], -16)
            Pruefe ((($stil -band 0x40000000) -ne 0) -and (($stil -band 0x00C00000) -eq 0)) "$name ist Kindfenster ohne Titelleiste"
            # Das eingebettete Fenster muss das Hauptfenster der App sein, erkennbar am Titel
            $erwartet = @{ "vorlage-app" = "Vorlage"; "fremde_app" = "Fremde App*" }[$name]
            $titel = [W]::Titel($kinder[$name])
            Pruefe ($titel -like $erwartet) "$name eingebettet ist das Hauptfenster · '$titel'"
        }
    }

    $nachricht = [W]::RegisterWindowMessage("RustAppUmgebung.Befehl")
    if ($kinder.Count -eq 2) {
        $h = Rechteck $hwnd
        $v = Rechteck $kinder["vorlage-app"]
        $f = Rechteck $kinder["fremde_app"]
        Pruefe ($v.Left -ge $h.Left -and $v.Top -gt $h.Top) "Aktiver Tab Vorlage liegt in der Umgebung · $($v.Left),$($v.Top)"
        Pruefe ($f.Right -le $h.Left) "Inaktiver Tab liegt außer Sicht · $($f.Left),$($f.Top)"

        # Strg+Tab aus einer App: dieselbe Nachricht, die das SDK schickt
        [void][W]::PostMessage($hwnd, $nachricht, [UIntPtr]1, [IntPtr]::Zero)
        Start-Sleep -Seconds 3
        Bild "2-fremd"
        $v = Rechteck $kinder["vorlage-app"]
        $f = Rechteck $kinder["fremde_app"]
        Pruefe ($f.Left -ge $h.Left -and $v.Right -le $h.Left) "Tab-Wechsel per App-Nachricht"
        $host_p.Refresh()
        Pruefe ($host_p.MainWindowTitle -like "*3 neu*") "Titel der App im Tab · '$($host_p.MainWindowTitle)'"

        [void][W]::PostMessage($hwnd, $nachricht, [UIntPtr]3, [IntPtr]::Zero)
        Start-Sleep -Seconds 2
        Bild "3-start"
        $f = Rechteck $kinder["fremde_app"]
        Pruefe ($f.Right -le $h.Left) "Startseite verdeckt keine App"
        [void][W]::PostMessage($hwnd, $nachricht, [UIntPtr]11, [IntPtr]::Zero)
        Start-Sleep -Seconds 1

        # Strg+W schließt den aktiven Tab, Strg+Umschalt+T holt ihn zurück
        $alt = @(Get-Process vorlage-app -ErrorAction SilentlyContinue)
        [void][W]::PostMessage($hwnd, $nachricht, [UIntPtr]6, [IntPtr]::Zero)
        $zu = $false
        foreach ($p in $alt) { if ($p.WaitForExit(10000)) { $zu = $true } }
        Pruefe ($zu -and @(Get-Process vorlage-app -ErrorAction SilentlyContinue).Count -eq 0) "Strg+W schließt den Tab"
        [void][W]::PostMessage($hwnd, $nachricht, [UIntPtr]7, [IntPtr]::Zero)
        $wieder = $null
        for ($i = 0; $i -lt 20 -and -not $wieder; $i++) {
            Start-Sleep -Milliseconds 500
            $wieder = Get-Process vorlage-app -ErrorAction SilentlyContinue | Select-Object -First 1
        }
        Pruefe ($null -ne $wieder) "Strg+Umschalt+T öffnet den Tab wieder"
        Start-Sleep -Seconds 3

        # Lösen: eigenes Fenster mit Titelleiste, kein Kind der Umgebung mehr. Einbetten: wieder im Tab.
        if ($wieder) {
            Pruefe ([W]::KindVon($hwnd, [uint32]$wieder.Id) -ne [IntPtr]::Zero) "Wieder geöffneter Tab ist eingebettet"
            [void][W]::PostMessage($hwnd, $nachricht, [UIntPtr]1001, [IntPtr]::Zero)
            Start-Sleep -Seconds 2
            $eigen = [W]::FensterMitTitel([uint32]$wieder.Id)
            Pruefe (([W]::KindVon($hwnd, [uint32]$wieder.Id) -eq [IntPtr]::Zero) -and ($eigen -ne [IntPtr]::Zero)) "Lösen macht ein eigenes Fenster mit Titelleiste"
            Bild "2b-geloest"
            [void][W]::PostMessage($hwnd, $nachricht, [UIntPtr]1002, [IntPtr]::Zero)
            Start-Sleep -Seconds 2
            Pruefe ([W]::KindVon($hwnd, [uint32]$wieder.Id) -ne [IntPtr]::Zero) "Zurück in den Tab bettet wieder ein"
        }
    }

    # 3. Nur eine Umgebung, Infobereich: Schließen versteckt, ein zweiter Start holt sie zurück
    $zweit = Start-Process "$t\app-umgebung.exe" -PassThru
    Pruefe ($zweit.WaitForExit(10000)) "Zweiter Start endet sofort"
    $host_p.Refresh()
    Pruefe (-not $host_p.HasExited) "Erste Umgebung läuft weiter"
    [void][W]::PostMessage($hwnd, 0x0010, [UIntPtr]0, [IntPtr]::Zero)
    Start-Sleep -Seconds 2
    $host_p.Refresh()
    Pruefe ((-not $host_p.HasExited) -and -not [W]::IsWindowVisible($hwnd)) "Schließen versteckt die Umgebung im Infobereich"
    Pruefe (@(Get-Process vorlage-app, fremde_app -ErrorAction SilentlyContinue).Count -eq 2) "Apps laufen im Hintergrund weiter"
    Bild "4-versteckt"
    $zweit = Start-Process "$t\app-umgebung.exe" -PassThru
    [void]$zweit.WaitForExit(10000)
    Start-Sleep -Seconds 2
    Pruefe ([W]::IsWindowVisible($hwnd)) "Zweiter Start holt die Umgebung zurück"
    Bild "5-zurueck"

    # Strg+Alt+Leertaste schaltet um: vorn wird versteckt, versteckt wird gezeigt
    [W]::Kuerzel(); Start-Sleep -Seconds 2
    $v1 = [W]::IsWindowVisible($hwnd)
    [W]::Kuerzel(); Start-Sleep -Seconds 2
    $v2 = [W]::IsWindowVisible($hwnd)
    Pruefe ($v1 -ne $v2) "Strg+Alt+Leertaste schaltet die Umgebung um · $v1 -> $v2"
    if (-not $v2) { [W]::Kuerzel(); Start-Sleep -Seconds 2 }

    # 4. Beenden: Umgebung beendet die Apps sanft und merkt sich die offenen Tabs
    $apps = @(Get-Process vorlage-app, fremde_app -ErrorAction SilentlyContinue)
    # Handle jetzt öffnen, sonst gibt es nach dem Ende keinen Exit-Code
    foreach ($p in $apps) { $null = $p.Handle }
    $namen = @{}; foreach ($p in $apps) { $namen[$p.Id] = $p.ProcessName }
    [void][W]::PostMessage($hwnd, $nachricht, [UIntPtr]5, [IntPtr]::Zero)
    $ende = $host_p.WaitForExit(20000)
    Pruefe $ende "Umgebung beendet sich"
    if (-not $ende) { Melde "Prozesse beim Schließen" (Prozesse) }
    Start-Sleep -Seconds 1
    $rest = @(Get-Process vorlage-app, fremde_app -ErrorAction SilentlyContinue)
    Pruefe ($rest.Count -eq 0) "Apps sind mit der Umgebung beendet"
    foreach ($p in $apps) { if ($p.HasExited) { Pruefe ($p.ExitCode -eq 0) "$($namen[$p.Id]) endet sanft · Code $($p.ExitCode)" } }
    $json = Get-Content "$t\konfig\einstellungen.json" -Raw
    Pruefe ($ende -and $json -match '"aktiver_tab": "vorlage/vorlage-app.exe"') "Offene Tabs gespeichert"
}
catch {
    $bericht.Add("ABBRUCH $_")
    $script:fehler++
}
finally {
    foreach ($n in @("app-umgebung", "vorlage-app", "fremde_app")) { Get-Process $n -ErrorAction SilentlyContinue | Stop-Process -Force }
    $proto = Get-Content "$t\konfig\protokoll.txt" -Raw -ErrorAction SilentlyContinue
    if ($proto) { Pruefe (-not ($proto -match "Infobereich nicht verfügbar")) "Symbol im Infobereich angelegt" }
    if ($proto) { Pruefe ($proto -match "Tastenkürzel Strg\+Alt\+Leertaste an") "Tastenkürzel registriert" }
    Melde "Protokoll der Umgebung" $proto
    $err = Get-Content "$t\umgebung-err.txt" -Raw -ErrorAction SilentlyContinue
    if ($err) { Melde "Umgebung stderr" $err }
    Melde "Ergebnis" ($bericht -join "`n")
}
if ($fehler -gt 0) { Write-Output "::error::$fehler Prüfungen fehlgeschlagen"; exit 1 }
