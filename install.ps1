param(
  [switch]$Local,
  [string]$Zip = "",
  [string]$Prefix = "$env:LOCALAPPDATA\megacook\bin",
  [string]$Repo = "",
  [switch]$NoHooks,
  [switch]$NoShims,
  [switch]$WithShims,
  [switch]$NoAutostart,
  [switch]$Start,
  [switch]$NoStart,
  [switch]$Uninstall
)

$ErrorActionPreference = "Stop"

if ([string]::IsNullOrWhiteSpace($Repo)) {
  if (-not [string]::IsNullOrWhiteSpace($env:MEGACOOK_REPO)) {
    $Repo = $env:MEGACOOK_REPO
  } else {
    $Repo = "https://github.com/yogeshsuryag/megacook"
  }
}

$shimsDir = Join-Path $env:APPDATA "megacook\shims"
$startMenuShortcut = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\megacook.lnk"
$runKeyPath = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run"
$runValueName = "tech.hacx.megacook"

function Stop-RunningMegacook {
  $cliBin = Join-Path $Prefix "megacook.exe"
  if (Test-Path $cliBin) {
    try { & $cliBin quit 2>$null } catch {}
  }
  for ($i = 0; $i -lt 10; $i++) {
    $procs = Get-Process -Name "megacook","megacook-gui" -ErrorAction SilentlyContinue
    if (-not $procs) { break }
    Start-Sleep -Milliseconds 200
  }
  Get-Process -Name "megacook","megacook-gui" -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
}

function Remove-FromUserPath([string]$Entry) {
  $cur = [Environment]::GetEnvironmentVariable("Path", "User")
  if ([string]::IsNullOrEmpty($cur)) { return }
  $parts = $cur.Split(';') | Where-Object { $_ -and ($_.TrimEnd('\') -ine $Entry.TrimEnd('\')) }
  [Environment]::SetEnvironmentVariable("Path", ($parts -join ';'), "User")
}

function Find-LocalSourceDir {
  if ($PSScriptRoot) {
    $scriptCargo = Join-Path $PSScriptRoot "Cargo.toml"
    if ((Test-Path $scriptCargo) -and (Select-String -Path $scriptCargo -Pattern 'name = "megacook"' -Quiet)) {
      return $PSScriptRoot
    }
  }
  if ((Test-Path ".\Cargo.toml") -and (Select-String -Path ".\Cargo.toml" -Pattern 'name = "megacook"' -Quiet)) {
    return (Get-Location).Path
  }
  return $null
}

if ($Uninstall) {
  Write-Host "Uninstalling megacook..."
  $cliBin = Join-Path $Prefix "megacook.exe"
  Stop-RunningMegacook
  if (Test-Path $cliBin) {
    try { & $cliBin shim uninstall 2>$null } catch {}
    try { & $cliBin uninstall --agent all 2>$null } catch {}
  }
  Remove-ItemProperty -Path $runKeyPath -Name "megacook" -ErrorAction SilentlyContinue
  Remove-ItemProperty -Path $runKeyPath -Name $runValueName -ErrorAction SilentlyContinue
  Remove-Item -Force $startMenuShortcut -ErrorAction SilentlyContinue
  Remove-Item -Recurse -Force $shimsDir -ErrorAction SilentlyContinue
  Remove-Item -Force (Join-Path $Prefix "megacook.exe") -ErrorAction SilentlyContinue
  Remove-Item -Force (Join-Path $Prefix "megacook-gui.exe") -ErrorAction SilentlyContinue
  Remove-Item -Force (Join-Path $Prefix "megacook.ico") -ErrorAction SilentlyContinue
  Remove-FromUserPath $shimsDir
  Remove-FromUserPath $Prefix
  Write-Host "megacook uninstalled cleanly."
  exit 0
}

New-Item -ItemType Directory -Force -Path $Prefix | Out-Null

function Install-FromSource([string]$SrcDir) {
  Write-Host "Building megacook (CLI + GUI-subsystem launcher) from $SrcDir..."
  Push-Location $SrcDir
  try {
    cargo build --release --bins
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
    Stop-RunningMegacook
    Copy-Item -Force "target\release\megacook.exe" (Join-Path $Prefix "megacook.exe")
    Copy-Item -Force "target\release\megacook-gui.exe" (Join-Path $Prefix "megacook-gui.exe")
    if (Test-Path "assets\icons\megacook.ico") {
      Copy-Item -Force "assets\icons\megacook.ico" (Join-Path $Prefix "megacook.ico")
    }
  } finally {
    Pop-Location
  }
}

$localDir = Find-LocalSourceDir

if ($Zip -ne "") {
  $tmp = Join-Path ([System.IO.Path]::GetTempPath()) ("megacook-zip-" + [System.Guid]::NewGuid().ToString("N"))
  Expand-Archive -Path $Zip -DestinationPath $tmp -Force
  try {
    $cargo = Get-ChildItem -Path $tmp -Filter Cargo.toml -Recurse -Depth 2 | Select-Object -First 1
    if (-not $cargo) { throw "Cargo.toml not found inside $Zip" }
    Install-FromSource $cargo.DirectoryName
  } finally {
    Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
  }
} elseif ($Local) {
  if (-not $localDir) { throw "-Local specified, but Cargo.toml for megacook was not found in script dir or cwd." }
  Install-FromSource $localDir
} elseif ($localDir) {
  Install-FromSource $localDir
} else {
  $tmp = Join-Path ([System.IO.Path]::GetTempPath()) ("megacook-src-" + [System.Guid]::NewGuid().ToString("N"))
  git clone --depth 1 $Repo $tmp
  if ($LASTEXITCODE -ne 0) { throw "git clone failed for $Repo" }
  try {
    Install-FromSource $tmp
  } finally {
    Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
  }
}

$userPath = [Environment]::GetEnvironmentVariable("Path", "User")
if ([string]::IsNullOrEmpty($userPath)) {
  [Environment]::SetEnvironmentVariable("Path", $Prefix, "User")
  $env:Path = "$env:Path;$Prefix"
} elseif ($userPath -notlike "*$Prefix*") {
  [Environment]::SetEnvironmentVariable("Path", "$userPath;$Prefix", "User")
  $env:Path = "$env:Path;$Prefix"
}

$cliBin = Join-Path $Prefix "megacook.exe"
$guiBin = Join-Path $Prefix "megacook-gui.exe"
$iconPath = Join-Path $Prefix "megacook.ico"

# Start Menu shortcut pointing to GUI-subsystem launcher (no console window flash)
$wsh = New-Object -ComObject WScript.Shell
$sc = $wsh.CreateShortcut($startMenuShortcut)
$sc.TargetPath = $guiBin
$sc.WorkingDirectory = $Prefix
$sc.Description = "megacook — Prompt precision assistant for coding agents"
if (Test-Path $iconPath) { $sc.IconLocation = $iconPath }
$sc.Save()
Write-Host "Installed Start Menu shortcut: $startMenuShortcut"

if (-not $NoAutostart) {
  Remove-ItemProperty -Path $runKeyPath -Name "megacook" -ErrorAction SilentlyContinue
  Set-ItemProperty -Path $runKeyPath -Name $runValueName -Value ('"' + $guiBin + '" --background')
  Write-Host "Registered login autostart in HKCU\...\Run ($runValueName)"
}

if (-not $NoHooks) {
  Write-Host "Configuring coding-agent hooks and prompt skill..."
  & $cliBin install --agent all
}

if (-not $NoShims) {
  Write-Host "Installing automatic CLI PTY wrapper shims (opt out with -NoShims or 'megacook shim uninstall')..."
  & $cliBin shim install
  $curUserPath = [Environment]::GetEnvironmentVariable("Path", "User")
  if ([string]::IsNullOrEmpty($curUserPath)) {
    [Environment]::SetEnvironmentVariable("Path", $shimsDir, "User")
    $env:Path = "$shimsDir;$env:Path"
  } elseif ($curUserPath -notlike "*$shimsDir*") {
    [Environment]::SetEnvironmentVariable("Path", "$shimsDir;$curUserPath", "User")
    $env:Path = "$shimsDir;$env:Path"
  }
  Write-Host "Prepended $shimsDir to user PATH (ahead of real agent binaries)."
}

if (-not $NoStart) {
  Start-Process -FilePath $guiBin -ArgumentList "--background"
  Write-Host "Started megacook in the background (quit anytime with 'megacook quit')."
}

Write-Host ""
& $cliBin doctor
