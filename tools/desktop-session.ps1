# Run Browser-Hell on its own Windows desktop so the app never appears on
# your working desktop (no windows, no taskbar entries, no focus stealing).
#
#   start   launch the app on the isolated desktop
#   stop    terminate the app started by this script
#   status  show whether it is running
#
# Examples
#   powershell -ExecutionPolicy Bypass -File tools/desktop-session.ps1 start
#   powershell -ExecutionPolicy Bypass -File tools/desktop-session.ps1 start -DebugPort 9222
#   powershell -ExecutionPolicy Bypass -File tools/desktop-session.ps1 stop
param(
  [ValidateSet('start', 'stop', 'status')]
  [string]$Action = 'start',
  [string]$Exe = (Join-Path $PSScriptRoot '..\target\release\browser-hell.exe'),
  [string]$Desktop = 'BrowserHellWork',
  [string]$DebugPort = '',
  [string]$DataRoot = '',
  [string]$StatePath = (Join-Path $env:TEMP 'browser-hell-session.json')
)

$ErrorActionPreference = 'Stop'

$native = @'
using System;
using System.Text;
using System.Runtime.InteropServices;

namespace BrowserHellSession {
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

if (-not ('BrowserHellSession.Native' -as [type])) {
  Add-Type -TypeDefinition $native -Language CSharp
}

function Read-State {
  if (Test-Path $StatePath) {
    try { return Get-Content $StatePath -Raw | ConvertFrom-Json } catch { return $null }
  }
  return $null
}

function Get-Running($state) {
  if (-not $state) { return $null }
  $p = Get-Process -Id $state.pid -ErrorAction SilentlyContinue
  if ($p) { return $p }
  return $null
}

function Write-State($state) {
  $state | ConvertTo-Json | Set-Content -Path $StatePath -Encoding utf8
}

$state = Read-State
$running = Get-Running $state

switch ($Action) {
  'status' {
    if ($running) {
      [pscustomobject]@{
        running      = $true
        pid          = $running.Id
        desktop      = $state.desktop
        started      = $state.started
        debugPort    = $state.debugPort
        dataRoot     = $state.dataRoot
        workingSetMB = [math]::Round($running.WorkingSet64 / 1MB, 1)
      } | ConvertTo-Json
    } else {
      @{ running = $false } | ConvertTo-Json
    }
    break
  }

  'stop' {
    if ($running) {
      & taskkill.exe /PID $running.Id /T /F | Out-Null
      Write-Output "stopped pid $($running.Id)"
    } else {
      Write-Output 'nothing to stop'
    }
    Remove-Item $StatePath -ErrorAction SilentlyContinue
    break
  }

  'start' {
    if ($running) {
      Write-Output "already running (pid $($running.Id) on desktop $($state.desktop))"
      break
    }
    $exePath = (Resolve-Path $Exe).Path
    if (-not (Test-Path $exePath)) { throw "executable not found: $exePath" }

    # Create (or reuse) the private desktop.
    $deskName = $Desktop
    $hDesk = [BrowserHellSession.Native]::CreateDesktopW($deskName, [IntPtr]::Zero, [IntPtr]::Zero, 0, 0x10000000, [IntPtr]::Zero)
    if ($hDesk -eq [IntPtr]::Zero) {
      # Already exists from an earlier run; the name is still usable.
      Write-Verbose "CreateDesktopW reused '$deskName' ($([Runtime.InteropServices.Marshal]::GetLastWin32Error()))"
    }

    $oldLocal = $env:LOCALAPPDATA
    $oldRoaming = $env:APPDATA
    $oldPort = $env:BROWSER_HELL_DEBUG_PORT
    $deskPtr = [IntPtr]::Zero
    try {
      if ($DataRoot) {
        $root = [IO.Path]::GetFullPath($DataRoot)
        New-Item -ItemType Directory -Force -Path $root | Out-Null
        $env:LOCALAPPDATA = Join-Path $root 'Local'
        $env:APPDATA = Join-Path $root 'Roaming'
        New-Item -ItemType Directory -Force -Path $env:LOCALAPPDATA, $env:APPDATA | Out-Null
      }
      if ($DebugPort) { $env:BROWSER_HELL_DEBUG_PORT = $DebugPort }
      else { Remove-Item Env:BROWSER_HELL_DEBUG_PORT -ErrorAction SilentlyContinue }

      $deskPtr = [Runtime.InteropServices.Marshal]::StringToHGlobalUni("winsta0\$deskName")
      $si = New-Object BrowserHellSession.STARTUPINFO
      $si.cb = [Runtime.InteropServices.Marshal]::SizeOf($si)
      $si.lpDesktop = $deskPtr
      $si.wShowWindow = 1
      $pi = New-Object BrowserHellSession.PROCESS_INFORMATION

      $cmd = New-Object System.Text.StringBuilder ('"' + $exePath + '"')
      $ok = [BrowserHellSession.Native]::CreateProcessW($exePath, $cmd, [IntPtr]::Zero, [IntPtr]::Zero,
        $false, 0, [IntPtr]::Zero, (Split-Path $exePath), [ref]$si, [ref]$pi)
      if (-not $ok) { throw "CreateProcessW failed: $([Runtime.InteropServices.Marshal]::GetLastWin32Error())" }

      [BrowserHellSession.Native]::CloseHandle($pi.hThread) | Out-Null
      [BrowserHellSession.Native]::CloseHandle($pi.hProcess) | Out-Null

      $record = [pscustomobject]@{
        pid       = $pi.dwProcessId
        desktop   = $deskName
        exe       = $exePath
        debugPort = $DebugPort
        dataRoot  = if ($DataRoot) { [IO.Path]::GetFullPath($DataRoot) } else { '' }
        started   = (Get-Date).ToString('s')
      }
      Write-State $record
      Start-Sleep -Milliseconds 500
      $record | ConvertTo-Json
    }
    finally {
      $env:LOCALAPPDATA = $oldLocal
      $env:APPDATA = $oldRoaming
      $env:BROWSER_HELL_DEBUG_PORT = $oldPort
      if ($deskPtr -ne [IntPtr]::Zero) { [Runtime.InteropServices.Marshal]::FreeHGlobal($deskPtr) }
      if ($hDesk -ne [IntPtr]::Zero) { [BrowserHellSession.Native]::CloseDesktop($hDesk) | Out-Null }
    }
    break
  }
}
