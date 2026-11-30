# Update + rollback test, runs INSIDE Windows Sandbox (scripts/sandbox/update-test.ps1).
# Input (read-only):  C:\aar-in    this script, serve.ps1, webview_fix.ps1
#                     C:\aar-pkgs  signed test installers OLD/NEW + manifests (build-update-test.sh)
# Output (writable):  C:\aar-out   results.json, log.txt, screenshots, done.txt
#
# Installs OLD, starts it like a user would, clicks "Update now" in the card,
# waits for NEW to be installed and started by the setup, then clicks "Install
# previous version" in the settings and waits for OLD again. After each step:
# settings, extensions and autostart kept, the old runtime gone, a settings backup.
param([string]$Old = "0.1.90", [string]$New = "0.1.91")

$ErrorActionPreference = "Continue"
$in = "C:\aar-in"; $pkgs = "C:\aar-pkgs"; $out = "C:\aar-out"
$results = New-Object System.Collections.ArrayList
function Log($m) { $line = "$(Get-Date -Format HH:mm:ss) $m"; Add-Content -Path "$out\log.txt" -Value $line -Encoding UTF8 }
function Result($name, $ok, $detail = "") {
  [void]$results.Add([ordered]@{ name = $name; ok = [bool]$ok; detail = "$detail" })
  Log ("{0} {1} {2}" -f ($(if ($ok) { "PASS" } else { "FAIL" })), $name, $detail)
}
function Finish {
  $results | ConvertTo-Json -Depth 4 | Set-Content "$out\results.json" -Encoding UTF8
  "done" | Set-Content "$out\done.txt"
  exit 0
}
. "$in\webview_fix.ps1"

Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Drawing
Add-Type @"
using System; using System.Runtime.InteropServices;
public static class UpdMouse {
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, uint x, uint y, uint d, IntPtr e);
  public static void Click(int x, int y) { SetCursorPos(x, y); mouse_event(2, 0, 0, 0, IntPtr.Zero); mouse_event(4, 0, 0, 0, IntPtr.Zero); }
}
"@
$AE = [System.Windows.Automation.AutomationElement]
$Scope = [System.Windows.Automation.TreeScope]

function WaitFor([scriptblock]$probe, [int]$seconds) {
  $end = (Get-Date).AddSeconds($seconds)
  do {
    $r = & $probe
    if ($r) { return $r }
    Start-Sleep 2
  } while ((Get-Date) -lt $end)
  return $null
}
function AarWindow {
  $procs = @(Get-Process aar-desktop -ErrorAction SilentlyContinue)
  foreach ($p in $procs) {
    $cond = New-Object System.Windows.Automation.PropertyCondition($AE::ProcessIdProperty, [int]$p.Id)
    $w = $AE::RootElement.FindAll($Scope::Children, $cond) | Where-Object { $_.Current.Name -eq "Aar" } | Select-Object -First 1
    if ($w) { return $w }
  }
  return $null
}
function ById($win, [string]$id) {
  if (-not $win) { return $null }
  $cond = New-Object System.Windows.Automation.PropertyCondition($AE::AutomationIdProperty, $id)
  return $win.FindFirst($Scope::Descendants, $cond)
}
function Press($el) {
  try { $el.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke(); return "invoke" }
  catch {
    $r = $el.Current.BoundingRectangle
    [UpdMouse]::Click([int]($r.X + $r.Width / 2), [int]($r.Y + $r.Height / 2))
    return "click"
  }
}
function Shot([string]$file) {
  $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
  $bmp = New-Object System.Drawing.Bitmap $b.Width, $b.Height
  $g = [System.Drawing.Graphics]::FromImage($bmp); $g.CopyFromScreen(0, 0, 0, 0, $bmp.Size); $g.Dispose()
  $bmp.Save("$out\$file"); $bmp.Dispose()
}
Add-Type -AssemblyName System.Windows.Forms
# Open the chat: Invoke on the mascot, else a real click (see widget_driver.py).
function OpenBubble {
  $win = WaitFor { AarWindow } 60
  if (-not $win) { return $null }
  if (ById $win "input") { return $win }
  $mascot = WaitFor { ById (AarWindow) "mascot" } 30
  if (-not $mascot) { return $null }
  $how = Press $mascot
  if (-not (WaitFor { ById (AarWindow) "input" } 10)) {
    $r = $mascot.Current.BoundingRectangle
    [UpdMouse]::Click([int]($r.X + $r.Width / 2), [int]($r.Y + $r.Height / 2))
    $how += "+click"
  }
  Log "bubble opened ($how)"
  return AarWindow
}
$uninstallKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Aar"
function InstalledVersion { (Get-ItemProperty $uninstallKey -ErrorAction SilentlyContinue).DisplayVersion }
function RunningVersion {
  $p = Get-Process aar-desktop -ErrorAction SilentlyContinue | Select-Object -First 1
  if ($p) { try { $p.MainModule.FileVersionInfo.ProductVersion } catch { "?" } }
}

Log "update test start (old $Old, new $New)"

# Local release server (the manifests point at it) ---------------------------
Start-Process powershell.exe -WindowStyle Hidden -ArgumentList "-NoProfile -ExecutionPolicy Bypass -File $in\serve.ps1 -Dir $pkgs -Port 8765"
$up = WaitFor { try { (Invoke-WebRequest "http://127.0.0.1:8765/latest.json" -UseBasicParsing -TimeoutSec 5).StatusCode -eq 200 } catch { $false } } 30
Result "local release server" $up

# 1. Install OLD --------------------------------------------------------------
$p = Start-Process "$pkgs\Aar_${Old}_x64-setup.exe" -ArgumentList "/S" -PassThru
$p.WaitForExit()
$dir = Join-Path $env:LOCALAPPDATA "Aar"
$exe = Join-Path $dir "aar-desktop.exe"
Result "install $Old" ((Test-Path $exe) -and (InstalledVersion) -eq $Old) "exit=$($p.ExitCode) registry=$(InstalledVersion)"
if (-not (Test-Path $exe)) { Finish }

# What must survive: settings, an extension, the aar config. What must go: stale runtime files.
$cfgDir = Join-Path $env:APPDATA "de.aar.ui"
$dataDir = Join-Path $env:LOCALAPPDATA "de.aar.ui"
New-Item -ItemType Directory -Force $cfgDir, "$dataDir\extensions", "$env:USERPROFILE\.aar" | Out-Null
'{"language":"de","hotkey":"Ctrl+Alt+Q","photoModel":"keep-me","autostart":true}' | Set-Content "$cfgDir\settings.json" -Encoding ASCII
"marker" | Set-Content "$dataDir\extensions\keep-me.txt"
# An aar config (unreachable model): no setup wizard over the chat.
'{"provider":"local","providers":{"local":{"name":"ollama","model":"x","base_url":"http://127.0.0.1:9"}}}' |
  Set-Content "$env:USERPROFILE\.aar\config.json" -Encoding ASCII
$stale = Join-Path $dir "python\Lib\site-packages\zz_stale_marker.py"
"# left over from an old runtime" | Set-Content $stale
Result "stale runtime file planted" (Test-Path $stale)

# Test endpoints (the signature check stays): process + user (for the restarted app).
foreach ($kv in @(@("AAR_DESKTOP_UPDATE_URL", "http://127.0.0.1:8765/latest.json"), @("AAR_DESKTOP_RELEASES_URL", "http://127.0.0.1:8765/releases.json"))) {
  [Environment]::SetEnvironmentVariable($kv[0], $kv[1], "User")
  Set-Item "Env:$($kv[0])" $kv[1]
}

# 2. Start OLD, update from the card -----------------------------------------
Start-Process $exe
$win = OpenBubble
Result "widget $Old running, chat open" ($win -ne $null) "running=$(RunningVersion)"
$btn = WaitFor { ById (AarWindow) "btn-update-install" } 90
Shot "1-update-card.png"
Result "update card offers $New" ($btn -ne $null)
if (-not $btn) { Finish }
$how = Press $btn
Log "pressed 'update now' ($how)"

$updated = WaitFor { (InstalledVersion) -eq $New -and (RunningVersion) -like "$New*" } 300
Start-Sleep 5
Shot "2-after-update.png"
Result "update: $New installed and started by the setup" $updated "registry=$(InstalledVersion) running=$(RunningVersion)"

function CheckKept([string]$step, [string]$backupOf) {
  $s = Get-Content "$cfgDir\settings.json" -Raw -ErrorAction SilentlyContinue | ConvertFrom-Json
  Result "${step}: settings kept" ($s.hotkey -eq "Ctrl+Alt+Q" -and $s.photoModel -eq "keep-me" -and $s.language -eq "de") "hotkey=$($s.hotkey) photoModel=$($s.photoModel)"
  Result "${step}: settings backup of $backupOf" (Test-Path "$cfgDir\settings.json.$backupOf.bak") ((Get-ChildItem "$cfgDir\settings.json.*.bak" -ErrorAction SilentlyContinue).Name -join ", ")
  Result "${step}: extension folder kept" (Test-Path "$dataDir\extensions\keep-me.txt")
  Result "${step}: aar config kept" (Test-Path "$env:USERPROFILE\.aar\config.json")
  $run = (Get-ItemProperty "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run" -ErrorAction SilentlyContinue).Aar
  Result "${step}: autostart entry" ($run -like "*aar-desktop.exe*") "$run"
  Result "${step}: old runtime files removed" (-not (Test-Path $stale))
  $py = Join-Path $dir "python\python.exe"
  $imp = & $py -c "import agent, acp, mcp; print('ok')" 2>&1 | Out-String
  Result "${step}: bundled runtime works" ($imp -match "ok") $imp.Trim()
  Result "${step}: only one widget running" (@(Get-Process aar-desktop -ErrorAction SilentlyContinue).Count -eq 1)
}
if ($updated) { CheckKept "update" $Old }
Get-Content "$out\server.log" -ErrorAction SilentlyContinue | ForEach-Object { Log "server: $_" }
if (-not $updated) { Finish }

# 3. Rollback from the settings ------------------------------------------------
"# left over again" | Set-Content $stale
$win = OpenBubble
$settings = WaitFor { ById (AarWindow) "btn-settings" } 30
if ($settings) { Press $settings | Out-Null }
$rb = WaitFor { ById (AarWindow) "btn-rollback" } 30
Result "settings show 'install previous version'" ($rb -ne $null)
if (-not $rb) { Finish }
Press $rb | Out-Null
$go = WaitFor { ById (AarWindow) "btn-rollback-go" } 60
Shot "3-rollback-ask.png"
Result "rollback offers $Old" ($go -ne $null)
if (-not $go) { Finish }
Press $go | Out-Null
$back = WaitFor { (InstalledVersion) -eq $Old -and (RunningVersion) -like "$Old*" } 300
Start-Sleep 5
Shot "4-after-rollback.png"
Result "rollback: $Old installed and started" $back "registry=$(InstalledVersion) running=$(RunningVersion)"
if ($back) { CheckKept "rollback" $New }
Get-Content "$out\server.log" -ErrorAction SilentlyContinue | Select-Object -Last 4 | ForEach-Object { Log "server: $_" }
Finish
