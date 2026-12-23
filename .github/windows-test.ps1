# Prüft das Einbetten unter echtem Windows: Umgebung mit zwei Apps starten,
# Kindfenster, Tab-Wechsel per App-Nachricht und sauberes Beenden kontrollieren.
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
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll")] public static extern IntPtr GetAncestor(IntPtr h, uint f);
    [DllImport("user32.dll")] public static extern int GetWindowLong(IntPtr h, int i);
    [DllImport("user32.dll")] public static extern uint RegisterWindowMessage(string s);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, UIntPtr w, IntPtr l);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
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

$fehler = @()
function Pruefe([bool] $ok, [string] $text) {
    if ($ok) { Write-Output "::notice::OK · $text" } else { Write-Output "::error::FEHLER · $text"; $script:fehler += $text }
}
function Bild([string] $name) {
    $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $bmp = New-Object System.Drawing.Bitmap $b.Width, $b.Height
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size)
    $bmp.Save((Join-Path $Ausgabe "$name.png"))
    $g.Dispose(); $bmp.Dispose()
}
function Rechteck([IntPtr] $h) { $r = New-Object W+RECT; [void][W]::GetWindowRect($h, [ref]$r); $r }

# Aufbau: Umgebung, App mit SDK, App ohne SDK. Mesa liefert OpenGL ohne Grafikkarte.
$t = Join-Path $env:RUNNER_TEMP "umgebung-test"
Remove-Item $t -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force "$t\apps\Vorlage", "$t\apps\Fremd", "$t\konfig", $Ausgabe | Out-Null
Copy-Item "$Bin\app-umgebung.exe" $t
Copy-Item "$Bin\vorlage-app.exe" "$t\apps\Vorlage"
Copy-Item "$Bin\examples\fremde_app.exe" "$t\apps\Fremd"
foreach ($d in @($t, "$t\apps\Vorlage", "$t\apps\Fremd")) { Copy-Item "$Mesa\*.dll" $d }
[IO.File]::WriteAllText("$t\konfig\einstellungen.json", '{"offene_tabs":["vorlage/vorlage-app.exe","fremd/fremde_app.exe"],"aktiver_tab":"vorlage/vorlage-app.exe"}')
$env:APP_UMGEBUNG_ORDNER = "$t\apps"
$env:APP_UMGEBUNG_KONFIG = "$t\konfig"
$env:GALLIUM_DRIVER = "llvmpipe"

$host_p = Start-Process "$t\app-umgebung.exe" -PassThru
$hwnd = [IntPtr]::Zero
for ($i = 0; $i -lt 60 -and $hwnd -eq [IntPtr]::Zero; $i++) {
    Start-Sleep -Milliseconds 500
    $host_p.Refresh()
    if ($host_p.HasExited) { break }
    $hwnd = $host_p.MainWindowHandle
}
Pruefe ($hwnd -ne [IntPtr]::Zero) "Umgebung hat ein Fenster"
if ($hwnd -eq [IntPtr]::Zero) { Bild "0-kein-fenster"; exit 1 }

# Beide Apps müssen als Kindfenster der Umgebung hängen
$kinder = @{}
for ($i = 0; $i -lt 80 -and $kinder.Count -lt 2; $i++) {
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
foreach ($name in @("vorlage-app", "fremde_app")) {
    Pruefe ($kinder.ContainsKey($name)) "$name ist eingebettet"
    if ($kinder.ContainsKey($name)) {
        $stil = [W]::GetWindowLong($kinder[$name], -16)
        Pruefe (($stil -band 0x40000000) -ne 0) "$name hat WS_CHILD"
        Pruefe (($stil -band 0x00C00000) -eq 0) "$name hat keine Titelleiste"
    }
}

if ($kinder.Count -eq 2) {
    $h = Rechteck $hwnd
    $v = Rechteck $kinder["vorlage-app"]
    $f = Rechteck $kinder["fremde_app"]
    Pruefe ($v.Left -ge $h.Left -and $v.Top -gt $h.Top) "Aktiver Tab Vorlage liegt in der Umgebung · $($v.Left),$($v.Top)"
    Pruefe ($f.Right -le $h.Left) "Inaktiver Tab liegt außer Sicht · $($f.Left),$($f.Top)"

    # Strg+Tab aus der App: dieselbe Nachricht, die das SDK schickt
    $nachricht = [W]::RegisterWindowMessage("RustAppUmgebung.Befehl")
    [void][W]::PostMessage($hwnd, $nachricht, [UIntPtr]1, [IntPtr]::Zero)
    Start-Sleep -Seconds 2
    Bild "2-fremd"
    $v = Rechteck $kinder["vorlage-app"]
    $f = Rechteck $kinder["fremde_app"]
    Pruefe ($f.Left -ge $h.Left -and $v.Right -le $h.Left) "Tab-Wechsel per App-Nachricht"

    [void][W]::PostMessage($hwnd, $nachricht, [UIntPtr]3, [IntPtr]::Zero)
    Start-Sleep -Seconds 2
    Bild "3-start"
    $f = Rechteck $kinder["fremde_app"]
    Pruefe ($f.Right -le $h.Left) "Startseite verdeckt keine App"
    [void][W]::PostMessage($hwnd, $nachricht, [UIntPtr]11, [IntPtr]::Zero)
    Start-Sleep -Seconds 1
}

# Schließen: Umgebung beendet die Apps sanft und merkt sich die offenen Tabs
$apps = Get-Process vorlage-app, fremde_app -ErrorAction SilentlyContinue
[void][W]::PostMessage($hwnd, 0x0010, [UIntPtr]0, [IntPtr]::Zero)
$ende = $host_p.WaitForExit(30000)
Pruefe $ende "Umgebung beendet sich"
Start-Sleep -Seconds 1
$rest = Get-Process vorlage-app, fremde_app -ErrorAction SilentlyContinue
Pruefe ($null -eq $rest) "Apps sind mit der Umgebung beendet"
foreach ($p in $apps) { $p.Refresh(); if ($p.HasExited) { Pruefe ($p.ExitCode -eq 0) "$($p.ProcessName) endet mit Code $($p.ExitCode)" } }
$json = Get-Content "$t\konfig\einstellungen.json" -Raw
Pruefe ($json -match "vorlage/vorlage-app.exe" -and $json -match "fremd/fremde_app.exe") "Offene Tabs gespeichert"
if ($rest) { $rest | Stop-Process -Force }

if ($fehler.Count -gt 0) { exit 1 }
