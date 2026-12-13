# Launch one build on an isolated desktop, let it settle, measure RAM/CPU,
# then kill it again. Everything runs in this process so the caller never
# blocks on a stray child and the build is always shut down before returning.
#
#   powershell -File tools/bench-run.ps1 -Exe .\bench\browser-hell-old.exe -DataRoot $env:TEMP\hell-lab-old
param(
  [Parameter(Mandatory = $true)][string]$Exe,
  [Parameter(Mandatory = $true)][string]$DataRoot,
  [string]$Desktop = 'BHBench',
  [int]$Settle = 10,
  [int]$Window = 10,
  [string]$Label = '',
  [string]$ExtraEnv = ''
)

$native = @'
using System;
using System.Text;
using System.Runtime.InteropServices;

namespace BrowserHellBench {
  [StructLayout(LayoutKind.Sequential)]
  public struct STARTUPINFO {
    public int cb;
    public IntPtr lpReserved, lpDesktop, lpTitle;
    public int dwX, dwY, dwXSize, dwYSize, dwXCountChars, dwYCountChars, dwFillAttribute, dwFlags;
    public short wShowWindow, cbReserved2;
    public IntPtr lpReserved2, hStdInput, hStdOutput, hStdError;
  }

  [StructLayout(LayoutKind.Sequential)]
  public struct PROCESS_INFORMATION {
    public IntPtr hProcess, hThread;
    public int dwProcessId, dwThreadId;
  }

  public static class Native {
    [DllImport("user32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
    public static extern IntPtr CreateDesktopW(string name, IntPtr device, IntPtr devmode, int flags, uint access, IntPtr sa);

    [DllImport("user32.dll", SetLastError = true)]
    public static extern bool CloseDesktop(IntPtr desktop);

    [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
    public static extern bool CreateProcessW(string app, StringBuilder cmd, IntPtr pa, IntPtr ta,
      bool inherit, uint flags, IntPtr env, string cwd, ref STARTUPINFO si, out PROCESS_INFORMATION pi);

    [DllImport("kernel32.dll", SetLastError = true)]
    public static extern bool CloseHandle(IntPtr handle);
  }
}
'@

if (-not ('BrowserHellBench.Native' -as [type])) {
  Add-Type -TypeDefinition $native -Language CSharp
}

$exePath = (Resolve-Path $Exe).Path
$root = [IO.Path]::GetFullPath($DataRoot)
if (-not (Test-Path $root)) { New-Item -ItemType Directory -Force -Path $root | Out-Null }

$hDesk = [BrowserHellBench.Native]::CreateDesktopW($Desktop, [IntPtr]::Zero, [IntPtr]::Zero, 0, 0x10000000, [IntPtr]::Zero)
$deskPtr = [Runtime.InteropServices.Marshal]::StringToHGlobalUni("winsta0\$Desktop")

$oldLocal = $env:LOCALAPPDATA
$oldRoaming = $env:APPDATA
$oldDebug = $env:BROWSER_HELL_DEBUG_PORT
$pi = New-Object BrowserHellBench.PROCESS_INFORMATION
try {
  $env:LOCALAPPDATA = Join-Path $root 'Local'
  $env:APPDATA = Join-Path $root 'Roaming'
  New-Item -ItemType Directory -Force -Path $env:LOCALAPPDATA, $env:APPDATA | Out-Null
  if ($ExtraEnv) {
    foreach ($pair in $ExtraEnv.Split(';')) {
      if (-not $pair) { continue }
      $kv = $pair.Split('=', 2)
      Set-Item -Path ("env:" + $kv[0]) -Value $kv[1]
    }
  }

  $si = New-Object BrowserHellBench.STARTUPINFO
  $si.cb = [Runtime.InteropServices.Marshal]::SizeOf($si)
  $si.lpDesktop = $deskPtr
  $si.wShowWindow = 1
  $cmd = New-Object System.Text.StringBuilder ('"' + $exePath + '"')
  $ok = [BrowserHellBench.Native]::CreateProcessW($exePath, $cmd, [IntPtr]::Zero, [IntPtr]::Zero,
    $false, 0, [IntPtr]::Zero, (Split-Path $exePath), [ref]$si, [ref]$pi)
  if (-not $ok) { throw "CreateProcessW failed: $([Runtime.InteropServices.Marshal]::GetLastWin32Error())" }
  [BrowserHellBench.Native]::CloseHandle($pi.hThread) | Out-Null

  Start-Sleep -Seconds $Settle

  $statePath = Join-Path $env:TEMP 'browser-hell-session.json'
  @{ pid = $pi.dwProcessId; desktop = $Desktop; exe = $exePath; dataRoot = $root; debugPort = $env:BROWSER_HELL_DEBUG_PORT } |
    ConvertTo-Json | Set-Content -Path $statePath -Encoding utf8

  $result = & (Join-Path $PSScriptRoot 'measure.ps1') -DataRoot $root -Seconds $Window -StatePath $statePath | ConvertFrom-Json
  $result | Add-Member -NotePropertyName label -NotePropertyValue ($(if ($Label) { $Label } else { Split-Path $Exe -Leaf })) -Force
  $result | ConvertTo-Json -Depth 4
}
finally {
  $env:LOCALAPPDATA = $oldLocal
  $env:APPDATA = $oldRoaming
  $env:BROWSER_HELL_DEBUG_PORT = $oldDebug
  [Runtime.InteropServices.Marshal]::FreeHGlobal($deskPtr)
  if ($hDesk -ne [IntPtr]::Zero) { [BrowserHellBench.Native]::CloseDesktop($hDesk) | Out-Null }
  if ($pi.dwProcessId) {
    & taskkill.exe /PID $pi.dwProcessId /T /F | Out-Null
    [BrowserHellBench.Native]::CloseHandle($pi.hProcess) | Out-Null
  }
}
