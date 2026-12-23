# Prüft Updates unter echtem Windows gegen das Release des letzten Builds:
# Eine veraltete App und die Umgebung selbst müssen sich beim Start erneuern,
# die Umgebung startet dafür einmal neu und öffnet die App dann in der neuen Version.
param(
    [Parameter(Mandatory)] [string] $Bin,
    [Parameter(Mandatory)] [string] $Mesa
)
$ErrorActionPreference = "Stop"
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class U {
    public delegate bool EnumProc(IntPtr h, IntPtr l);
    [DllImport("user32.dll")] public static extern bool EnumChildWindows(IntPtr p, EnumProc cb, IntPtr l);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll")] public static extern IntPtr GetAncestor(IntPtr h, uint f);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, UIntPtr w, IntPtr l);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int InternalGetWindowText(IntPtr h, System.Text.StringBuilder s, int n);
    public static string Titel(IntPtr h) { var s = new System.Text.StringBuilder(512); InternalGetWindowText(h, s, 512); return s.ToString(); }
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
function Summe([string] $p) { (Get-FileHash $p -Algorithm SHA256).Hash.ToLower() }

# Release des letzten Builds mit Prüfsummen
$kopf = @{ Authorization = "Bearer $env:UPDATE_TOKEN"; Accept = "application/vnd.github+json" }
try {
    $rel = Invoke-RestMethod "https://api.github.com/repos/$env:UPDATE_REPO/releases/latest" -Headers $kopf
} catch {
    Melde "Update-Test" "Noch kein Release, Test übersprungen"
    exit 0
}
$digest = @{}
foreach ($a in $rel.assets) { if ($a.digest) { $digest[$a.name] = ($a.digest -replace '^sha256:', '').ToLower() } }
if (-not $digest["app-umgebung.exe"] -or -not $digest["vorlage-app.exe"]) {
    Melde "Update-Test" "Release $($rel.tag_name) ohne die exe oder ohne Prüfsumme, Test übersprungen"
    exit 0
}

# Aufbau: aktuelle Umgebung, als Vorlage getarnt eine andere App, verknüpft mit diesem Repo
$t = Join-Path $env:RUNNER_TEMP "update-test"
Remove-Item $t -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force "$t\apps\Vorlage", "$t\konfig" | Out-Null
Copy-Item "$Bin\app-umgebung.exe" $t
Copy-Item "$Bin\examples\fremde_app.exe" "$t\apps\Vorlage\vorlage-app.exe"
[IO.File]::WriteAllText("$t\apps\Vorlage\app.toml", "github = `"$env:UPDATE_REPO`"`n")
foreach ($d in @($t, "$t\apps\Vorlage")) { Copy-Item "$Mesa\*.dll" $d }
[IO.File]::WriteAllText("$t\konfig\einstellungen.json", '{"offene_tabs":["vorlage/vorlage-app.exe"],"aktiver_tab":"vorlage/vorlage-app.exe"}')
$env:APP_UMGEBUNG_ORDNER = "$t\apps"
$env:APP_UMGEBUNG_KONFIG = "$t\konfig"
$env:APP_UMGEBUNG_TOKEN = $env:UPDATE_TOKEN
$env:GALLIUM_DRIVER = "llvmpipe"

$umgebung_veraltet = (Summe "$t\app-umgebung.exe") -ne $digest["app-umgebung.exe"]
Pruefe ((Summe "$t\apps\Vorlage\vorlage-app.exe") -ne $digest["vorlage-app.exe"]) "App ist vor dem Start veraltet"
if (-not $umgebung_veraltet) { $bericht.Add("HINWEIS Umgebung gleicht schon dem Release, Neustart wird nicht geprüft") }

try {
    $a = Start-Process "$t\app-umgebung.exe" -PassThru
    $neu = $null
    $kind = [IntPtr]::Zero
    for ($i = 0; $i -lt 180; $i++) {
        Start-Sleep -Milliseconds 500
        $hosts = @(Get-Process app-umgebung -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowHandle -ne [IntPtr]::Zero })
        if ($umgebung_veraltet) { $hosts = @($hosts | Where-Object { $_.Id -ne $a.Id }) }
        $v = Get-Process vorlage-app -ErrorAction SilentlyContinue | Select-Object -First 1
        if ($hosts.Count -gt 0 -and $v) {
            $neu = $hosts[0]
            $kind = [U]::KindVon($neu.MainWindowHandle, [uint32]$v.Id)
            if ($kind -ne [IntPtr]::Zero) { break }
        }
    }
    Start-Sleep -Seconds 2
    Pruefe ((Summe "$t\apps\Vorlage\vorlage-app.exe") -eq $digest["vorlage-app.exe"]) "App auf $($rel.tag_name) aktualisiert"
    if ($umgebung_veraltet) {
        Pruefe ((Summe "$t\app-umgebung.exe") -eq $digest["app-umgebung.exe"]) "Umgebung auf $($rel.tag_name) aktualisiert"
        Pruefe ($null -ne $neu -and $neu.Id -ne $a.Id) "Umgebung hat sich neu gestartet"
    }
    Pruefe ($kind -ne [IntPtr]::Zero) "Neue App ist eingebettet"
    if ($kind -ne [IntPtr]::Zero) {
        $titel = [U]::Titel($kind)
        Pruefe ($titel -like "Vorlage*") "Gestartet ist die neue Version · '$titel'"
    }
    if ($neu) {
        $null = $neu.Handle
        [void][U]::PostMessage($neu.MainWindowHandle, 0x0010, [UIntPtr]0, [IntPtr]::Zero)
        Pruefe ($neu.WaitForExit(20000)) "Neue Umgebung beendet sich"
    }
}
catch {
    $bericht.Add("ABBRUCH $_")
    $script:fehler++
}
finally {
    foreach ($n in @("app-umgebung", "vorlage-app", "fremde_app")) { Get-Process $n -ErrorAction SilentlyContinue | Stop-Process -Force }
    Melde "Update-Protokoll" (Get-Content "$t\konfig\protokoll.txt" -Raw -ErrorAction SilentlyContinue)
    Melde "Update-Ergebnis" ($bericht -join "`n")
}
if ($fehler -gt 0) { Write-Output "::error::$fehler Update-Prüfungen fehlgeschlagen"; exit 1 }
