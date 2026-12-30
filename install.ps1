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
  [switch]$Uninstall,
  [switch]$FromSource
)

$ErrorActionPreference = "Stop"
try { [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12 } catch {}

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

function Get-ReleaseBase {
  $base = $Repo.TrimEnd('/')
  if ($base.EndsWith('.git')) { $base = $base.Substring(0, $base.Length - 4) }
  if (-not [string]::IsNullOrWhiteSpace($env:MEGACOOK_VERSION)) {
    return "$base/releases/download/$($env:MEGACOOK_VERSION)"
  }
  return "$base/releases/latest/download"
}

function Get-ReleaseTargets {
  $arch = $env:PROCESSOR_ARCHITEW6432
  if ([string]::IsNullOrWhiteSpace($arch)) { $arch = $env:PROCESSOR_ARCHITECTURE }
  switch ("$arch".ToUpperInvariant()) {
    "AMD64" { return @("x86_64-pc-windows-msvc", "x86_64-pc-windows-gnu") }
    "ARM64" { return @("aarch64-pc-windows-msvc") }
    default { return @() }
  }
}

# Downloads the prebuilt release zip for this CPU and verifies it against SHA256SUMS.
# Returns the extracted directory, or $null so the caller falls back to a source build.
# Throws on a checksum mismatch.
function Get-PrebuiltRelease {
  $targets = @(Get-ReleaseTargets)
  if ($targets.Count -eq 0) {
    Write-Host "No prebuilt megacook target for this CPU architecture."
    return $null
  }
  $base = Get-ReleaseBase
  $tmp = Join-Path ([System.IO.Path]::GetTempPath()) ("megacook-prebuilt-" + [System.Guid]::NewGuid().ToString("N"))
  New-Item -ItemType Directory -Force -Path $tmp | Out-Null
  $sums = Join-Path $tmp "SHA256SUMS"
  try {
    Invoke-WebRequest -UseBasicParsing -Uri "$base/SHA256SUMS" -OutFile $sums
  } catch {
    Write-Host "Could not download SHA256SUMS from $base."
    Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
    return $null
  }
  $sumLines = Get-Content $sums
  foreach ($t in $targets) {
    $asset = "megacook-$t.zip"
    $zipPath = Join-Path $tmp $asset
    Write-Host "Looking for prebuilt megacook ($asset) at $base ..."
    try {
      Invoke-WebRequest -UseBasicParsing -Uri "$base/$asset" -OutFile $zipPath
    } catch {
      continue
    }
    $expected = $null
    foreach ($line in $sumLines) {
      $parts = $line.Trim() -split '\s+'
      if ($parts.Count -ge 2 -and $parts[1].TrimStart('*') -eq $asset) { $expected = $parts[0].ToLowerInvariant(); break }
    }
    if (-not $expected) {
      Write-Host "No checksum listed for $asset."
      continue
    }
    $actual = (Get-FileHash -Algorithm SHA256 -Path $zipPath).Hash.ToLowerInvariant()
    if ($actual -ne $expected) {
      Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
      throw "SHA256 mismatch for $asset (expected $expected, got $actual). Aborting."
    }
    Write-Host "Verified SHA256 of $asset."
    $out = Join-Path $tmp "extracted"
    Expand-Archive -Path $zipPath -DestinationPath $out -Force
    if (-not (Test-Path (Join-Path $out "megacook.exe"))) {
      $nested = Get-ChildItem -Path $out -Filter megacook.exe -Recurse -Depth 2 | Select-Object -First 1
      if ($nested) { $out = $nested.DirectoryName }
    }
    if (-not (Test-Path (Join-Path $out "megacook.exe"))) {
      Write-Host "Prebuilt archive did not contain megacook.exe."
      continue
    }
    Write-Host "Using prebuilt megacook release binary for $t."
    return $out
  }
  Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
  return $null
}

function Install-Prebuilt([string]$Dir) {
  Stop-RunningMegacook
  Copy-Item -Force (Join-Path $Dir "megacook.exe") (Join-Path $Prefix "megacook.exe")
  $gui = Join-Path $Dir "megacook-gui.exe"
  if (Test-Path $gui) {
    Copy-Item -Force $gui (Join-Path $Prefix "megacook-gui.exe")
  } else {
    Copy-Item -Force (Join-Path $Dir "megacook.exe") (Join-Path $Prefix "megacook-gui.exe")
  }
  $ico = Join-Path $Dir "assets\icons\megacook.ico"
  if (Test-Path $ico) {
    Copy-Item -Force $ico (Join-Path $Prefix "megacook.ico")
  }
}

function Install-FromSourceOrClone {
  if ($localDir) {
    Install-FromSource $localDir
    return
  }
  $tmp = Join-Path ([System.IO.Path]::GetTempPath()) ("megacook-src-" + [System.Guid]::NewGuid().ToString("N"))
  git clone --depth 1 $Repo $tmp
  if ($LASTEXITCODE -ne 0) { throw "git clone failed for $Repo" }
  try {
    Install-FromSource $tmp
  } finally {
    Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
  }
}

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
} else {
  $prebuilt = $null
  if (-not $FromSource) {
    $prebuilt = Get-PrebuiltRelease
  }
  if ($prebuilt) {
    Install-Prebuilt $prebuilt
  } else {
    if (-not $FromSource) {
      Write-Host "Falling back to building megacook from source with cargo..."
    }
    Install-FromSourceOrClone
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
