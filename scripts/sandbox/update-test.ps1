# Update + rollback test in a fresh Windows Sandbox (nothing runs on the host).
# Needs the signed test installers from the build VM first:
#   wsl -d Ubuntu-aarui -u root -- bash /mnt/b/Github_my/aar_ui/scripts/wsl/build-update-test.sh
#   powershell -ExecutionPolicy Bypass -File scripts\sandbox\update-test.ps1 [-KeepOpen]
# Data: <Root>\update-test\pkgs (installers, manifests), \in (scripts), \out (results, screenshots).
param(
  [string]$Root = "E:\Windows_Sandbox",
  [string]$Old = "0.1.90",
  [string]$New = "0.1.91",
  [int]$TimeoutMinutes = 30,
  [switch]$KeepOpen
)
$ErrorActionPreference = "Stop"
$repo = Resolve-Path "$PSScriptRoot\..\.."
$base = Join-Path $Root "update-test"
$pkgs = Join-Path $base "pkgs"
$in = Join-Path $base "in"
$out = Join-Path $base "out"
foreach ($f in "Aar_${Old}_x64-setup.exe", "Aar_${New}_x64-setup.exe", "latest.json", "releases.json") {
  if (-not (Test-Path (Join-Path $pkgs $f))) { throw "missing $pkgs\$f - run scripts/wsl/build-update-test.sh first" }
}
Remove-Item -Recurse -Force $in, $out -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $in, $out | Out-Null
Copy-Item "$repo\tests\sandbox\update_inside.ps1", "$repo\tests\sandbox\serve.ps1", "$repo\tests\sandbox\webview_fix.ps1" $in

$config = @"
<Configuration>
  <Networking>Enable</Networking>
  <MemoryInMB>6144</MemoryInMB>
  <ClipboardRedirection>Disable</ClipboardRedirection>
  <MappedFolders>
    <MappedFolder><HostFolder>$in</HostFolder><SandboxFolder>C:\aar-in</SandboxFolder><ReadOnly>true</ReadOnly></MappedFolder>
    <MappedFolder><HostFolder>$pkgs</HostFolder><SandboxFolder>C:\aar-pkgs</SandboxFolder><ReadOnly>true</ReadOnly></MappedFolder>
    <MappedFolder><HostFolder>$out</HostFolder><SandboxFolder>C:\aar-out</SandboxFolder><ReadOnly>false</ReadOnly></MappedFolder>
  </MappedFolders>
</Configuration>
"@

$mutex = New-Object System.Threading.Mutex($false, "Global\aar-windows-sandbox")
Write-Host "==> waiting for the sandbox slot"
[void]$mutex.WaitOne()
$id = $null
try {
  Write-Host "==> starting Windows Sandbox (update $Old -> $New)"
  $started = wsb start --config $config --raw | ConvertFrom-Json
  $id = $started.Id
  if (-not $id) { throw "wsb start failed: $started" }
  # A user session (GUI, per-user install) exists only with a connected client.
  Start-Process wsb -ArgumentList "connect", "--id", $id
  $ErrorActionPreference = "Continue"
  $deadline = (Get-Date).AddMinutes(5)
  do {
    Start-Sleep 5
    wsb exec --id $id -c "cmd /c exit 0" -r ExistingLogin 2>&1 | Out-Null
  } until ($LASTEXITCODE -eq 0 -or (Get-Date) -gt $deadline)
  if ($LASTEXITCODE -ne 0) { throw "sandbox user session did not come up" }

  $cmdArgs = "-NoProfile -ExecutionPolicy Bypass -File C:\aar-in\update_inside.ps1 -Old $Old -New $New"
  Write-Host "==> running the update test inside the sandbox"
  Start-Job -ScriptBlock { param($id, $a) wsb exec --id $id -c "powershell.exe $a" -r ExistingLogin } -ArgumentList $id, $cmdArgs | Out-Null
  $deadline = (Get-Date).AddMinutes($TimeoutMinutes)
  $shown = 0
  while (-not (Test-Path "$out\done.txt") -and (Get-Date) -lt $deadline) {
    Start-Sleep 5
    # The sandbox may be writing the log right now: try again next round.
    $lines = @(Get-Content "$out\log.txt" -ErrorAction SilentlyContinue)
    if ($lines.Count -gt $shown) {
      $lines | Select-Object -Skip $shown | ForEach-Object { Write-Host "    $_" }
      $shown = $lines.Count
    }
  }
  if (-not (Test-Path "$out\done.txt")) { Write-Warning "timeout after $TimeoutMinutes min" }
}
finally {
  Get-Job | Remove-Job -Force -ErrorAction SilentlyContinue
  if ($id -and $KeepOpen) { Write-Host "    sandbox left running (wsb stop --id $id)" }
  elseif ($id) { wsb stop --id $id 2>&1 | Out-Null; Write-Host "==> sandbox stopped" }
  $mutex.ReleaseMutex(); $mutex.Dispose()
}

$results = Get-Content "$out\results.json" -Raw -ErrorAction SilentlyContinue | ConvertFrom-Json
if (-not $results) { Write-Error "no results"; exit 2 }
$failed = @($results | Where-Object { -not $_.ok })
Write-Host ""
$results | ForEach-Object { Write-Host ("{0}  {1}  {2}" -f ($(if ($_.ok) { "PASS" } else { "FAIL" })), $_.name, $_.detail) }
Write-Host ""
if ($failed.Count) { Write-Host "$($failed.Count) FAILED" -ForegroundColor Red; exit 1 }
Write-Host "ALL PASSED" -ForegroundColor Green
