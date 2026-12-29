<#
.SYNOPSIS
  Install megacook on Windows from GitHub Releases, a local checkout, or a source zip.
#>
param(
  [string]$Repo = $(if ($env:MEGACOOK_REPO) { $env:MEGACOOK_REPO } else { "https://github.com/yogeshsuryag/megacook" }),
  [string]$Version = "latest",
  [string]$Local = "",
  [string]$Zip = "",
  [string]$Prefix = "$env:LOCALAPPDATA\megacook\bin",
  [switch]$NoHooks,
  [switch]$WithShims
)

$ErrorActionPreference = "Stop"
New-Item -ItemType Directory -Force -Path $Prefix | Out-Null

function Install-FromSource([string]$SrcDir) {
  if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    throw "cargo not found on PATH. Install Rust from https://rustup.rs first."
  }
  Write-Host "Building megacook from source in $SrcDir..."
  Push-Location $SrcDir
  try {
    cargo build --release
    if ($LASTEXITCODE -ne 0) { throw "cargo build --release failed" }
    Copy-Item -Force (Join-Path $SrcDir "target\release\megacook.exe") (Join-Path $Prefix "megacook.exe")
    Write-Host "Installed megacook -> $Prefix\megacook.exe"
  } finally {
    Pop-Location
  }
}

function Try-DownloadRelease {
  $asset = "megacook-x86_64-pc-windows-msvc.zip"
  $base = $Repo.TrimEnd("/")
  $url = if ($Version -eq "latest") {
    "$base/releases/latest/download/$asset"
  } else {
    "$base/releases/download/$Version/$asset"
  }

  $tmp = Join-Path ([System.IO.Path]::GetTempPath()) ("megacook-dl-" + [System.Guid]::NewGuid().ToString("N"))
  New-Item -ItemType Directory -Force -Path $tmp | Out-Null
  try {
    Write-Host "Checking for prebuilt release at $url..."
    $archive = Join-Path $tmp $asset
    Invoke-WebRequest -Uri $url -OutFile $archive -UseBasicParsing
    Expand-Archive -Path $archive -DestinationPath $tmp -Force
    $exe = Get-ChildItem -Path $tmp -Filter "megacook.exe" -Recurse | Select-Object -First 1
    if ($null -ne $exe) {
      Copy-Item -Force $exe.FullName (Join-Path $Prefix "megacook.exe")
      Write-Host "Installed prebuilt megacook -> $Prefix\megacook.exe"
      return $true
    }
  } catch {
    return $false
  } finally {
    Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
  }
  return $false
}

if ($Local -ne "") {
  Install-FromSource $Local
} elseif ($Zip -ne "") {
  $tmp = Join-Path ([System.IO.Path]::GetTempPath()) ("megacook-zip-" + [System.Guid]::NewGuid().ToString("N"))
  New-Item -ItemType Directory -Force -Path $tmp | Out-Null
  try {
    Expand-Archive -Path $Zip -DestinationPath $tmp -Force
    $toml = Get-ChildItem -Path $tmp -Filter "Cargo.toml" -Recurse | Select-Object -First 1
    if ($null -eq $toml) { throw "Cargo.toml not found inside $Zip" }
    Install-FromSource $toml.Directory.FullName
  } finally {
    Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
  }
} elseif ((Test-Path ".\Cargo.toml") -and (Select-String -Path ".\Cargo.toml" -Pattern 'name = "megacook"' -Quiet)) {
  if (-not (Try-DownloadRelease)) {
    Write-Host "No prebuilt release found; building from current checkout..."
    Install-FromSource (Get-Location).Path
  }
} else {
  if (-not (Try-DownloadRelease)) {
    $tmp = Join-Path ([System.IO.Path]::GetTempPath()) ("megacook-src-" + [System.Guid]::NewGuid().ToString("N"))
    git clone --depth 1 $Repo $tmp
    if ($LASTEXITCODE -ne 0) { throw "git clone failed for $Repo" }
    try {
      Install-FromSource $tmp
    } finally {
      Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
    }
  }
}

$userPath = [Environment]::GetEnvironmentVariable("Path", "User")
if ([string]::IsNullOrEmpty($userPath)) {
  [Environment]::SetEnvironmentVariable("Path", $Prefix, "User")
  $env:Path = "$env:Path;$Prefix"
  Write-Host "Added $Prefix to user PATH."
} elseif ($userPath -notlike "*$Prefix*") {
  [Environment]::SetEnvironmentVariable("Path", "$userPath;$Prefix", "User")
  $env:Path = "$env:Path;$Prefix"
  Write-Host "Added $Prefix to user PATH."
}

$bin = Join-Path $Prefix "megacook.exe"
if (-not $NoHooks) {
  Write-Host "Configuring coding-agent hooks and prompt skill..."
  & $bin install --agent all
}

if ($WithShims) {
  Write-Host "Installing opt-in CLI PTY wrapper shims..."
  & $bin shim install
  $shimsDir = Join-Path $env:APPDATA "megacook\shims"
  $curUserPath = [Environment]::GetEnvironmentVariable("Path", "User")
  if ([string]::IsNullOrEmpty($curUserPath)) {
    [Environment]::SetEnvironmentVariable("Path", $shimsDir, "User")
    $env:Path = "$shimsDir;$env:Path"
    Write-Host "Prepended $shimsDir to user PATH (ahead of real agent binaries)."
  } elseif ($curUserPath -notlike "*$shimsDir*") {
    [Environment]::SetEnvironmentVariable("Path", "$shimsDir;$curUserPath", "User")
    $env:Path = "$shimsDir;$env:Path"
    Write-Host "Prepended $shimsDir to user PATH (ahead of real agent binaries)."
  }
}

Write-Host ""
& $bin doctor
