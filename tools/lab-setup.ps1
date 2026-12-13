# Build an isolated, repeatable profile for before/after measurements.
#   powershell -File tools/lab-setup.ps1 -Root C:\Users\Admin\AppData\Local\Temp\hell-lab
param(
  [string]$Root = (Join-Path $env:TEMP 'hell-lab'),
  [int]$Tabs = 6
)

$root = [IO.Path]::GetFullPath($Root)
if (Test-Path $root) { Remove-Item $root -Recurse -Force }
$roaming = Join-Path $root 'Roaming\Browser-Hell'
New-Item -ItemType Directory -Force -Path $roaming, (Join-Path $root 'Local') | Out-Null

$profile = [ordered]@{
  settings = [ordered]@{
    theme = 'dark'; accent = 'ember'; search = 'google'; homepage = 'hell://newtab'
    bookmarks_bar = $true; restore_session = $true; animations = $true; open_links_new_tab = $false
  }
  history = @()
  bookmarks = @()
  downloads = @()
  session = @(1..$Tabs | ForEach-Object { "http://127.0.0.$_`:5100/" })
  next_bookmark = 0
}
$json = $profile | ConvertTo-Json -Depth 6
[IO.File]::WriteAllText((Join-Path $roaming 'profile.json'), $json, (New-Object System.Text.UTF8Encoding($false)))
Write-Output $root
