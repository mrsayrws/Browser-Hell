# Report memory and CPU for a Browser-Hell instance started by
# tools/desktop-session.ps1 with a private -DataRoot.
#   powershell -File tools/measure.ps1 -DataRoot C:\path\to\lab -Seconds 10
param(
  [Parameter(Mandatory = $true)][string]$DataRoot,
  [int]$Seconds = 10,
  [string]$StatePath = (Join-Path $env:TEMP 'browser-hell-session.json')
)

$root = [IO.Path]::GetFullPath($DataRoot)
$state = if (Test-Path $StatePath) { Get-Content $StatePath -Raw | ConvertFrom-Json } else { $null }
$appPid = if ($state) { [int]$state.pid } else { 0 }

$webviews = Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'" |
  Where-Object { $_.CommandLine -and $_.CommandLine.Contains($root) }

function Proc-Type($cmd) {
  if ($cmd -match '--type=([a-z-]+)') { return $matches[1] }
  'browser'
}

$rows = @()
foreach ($p in $webviews) {
  $rows += [pscustomobject]@{ pid = $p.ProcessId; type = (Proc-Type $p.CommandLine) }
}
if ($appPid) { $rows += [pscustomobject]@{ pid = $appPid; type = 'app' } }

$before = @{}
foreach ($r in $rows) {
  $proc = Get-Process -Id $r.pid -ErrorAction SilentlyContinue
  if ($proc) { $before[$r.pid] = $proc.CPU }
}

Start-Sleep -Seconds $Seconds

$totalWs = 0; $totalPrivate = 0; $cpuDelta = 0.0; $alive = 0
$types = @{}
foreach ($r in $rows) {
  $proc = Get-Process -Id $r.pid -ErrorAction SilentlyContinue
  if (-not $proc) { continue }
  $alive++
  $totalWs += $proc.WorkingSet64
  $totalPrivate += $proc.PrivateMemorySize64
  $b = 0.0
  if ($before.ContainsKey($r.pid)) { $b = [double]$before[$r.pid] }
  $cpuDelta += [double]$proc.CPU - $b
  $types[$r.type] = 1 + [int]$types[$r.type]
}

[pscustomobject]@{
  dataRoot = $root
  processes = $alive
  byType = $types
  workingSetMB = [math]::Round($totalWs / 1MB, 1)
  privateMB = [math]::Round($totalPrivate / 1MB, 1)
  cpuSecondsInWindow = [math]::Round($cpuDelta, 2)
  windowSeconds = $Seconds
  cpuPercentOfOneCore = [math]::Round(100 * $cpuDelta / $Seconds, 1)
} | ConvertTo-Json -Depth 4
