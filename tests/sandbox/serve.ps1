# Tiny static file server for the update test (runs INSIDE Windows Sandbox):
# serves the files of -Dir (no subfolders) at http://127.0.0.1:<Port>/.
param([string]$Dir, [int]$Port = 8765, [string]$Log = "C:\aar-out\server.log")
$listener = New-Object System.Net.HttpListener
$listener.Prefixes.Add("http://127.0.0.1:$Port/")
$listener.Start()
Add-Content $Log "$(Get-Date -Format HH:mm:ss) listening on $Port, serving $Dir"
while ($listener.IsListening) {
  $ctx = $listener.GetContext()
  $name = [IO.Path]::GetFileName([Uri]::UnescapeDataString($ctx.Request.Url.AbsolutePath))
  $file = if ($name) { Join-Path $Dir $name } else { "" }
  if ($file -and (Test-Path -LiteralPath $file -PathType Leaf)) {
    $bytes = [IO.File]::ReadAllBytes($file)
    $ctx.Response.ContentType = if ($name -like "*.json") { "application/json" } else { "application/octet-stream" }
    $ctx.Response.ContentLength64 = $bytes.Length
    try { $ctx.Response.OutputStream.Write($bytes, 0, $bytes.Length) } catch {}
    Add-Content $Log "$(Get-Date -Format HH:mm:ss) 200 $name ($($bytes.Length) bytes)"
  } else {
    $ctx.Response.StatusCode = 404
    Add-Content $Log "$(Get-Date -Format HH:mm:ss) 404 $($ctx.Request.Url.AbsolutePath)"
  }
  $ctx.Response.Close()
}
