# Install the `ow` command for the current user.
# Local:  powershell -ExecutionPolicy Bypass -File .\setup.ps1 [-NoPath]
# Remote: irm https://raw.githubusercontent.com/ciao22king/OpenWork/main/setup.ps1 | iex
# Set OW_PREFIX to change the install folder, OW_REF to pick a branch or tag.
param([switch]$NoPath)

$ErrorActionPreference = "Stop"

$StartDir = (Get-Location).Path
$Cleanup = ""
function Fail($Message) {
    if ($Cleanup) {
        Set-Location $StartDir
        Remove-Item -Recurse -Force $Cleanup -ErrorAction SilentlyContinue
    }
    throw "Error: $Message"
}

function Set-OpenWorkPath([string]$InstallDir) {
    if ($NoPath) {
        Write-Host "Add $InstallDir to PATH to run ow from any folder."
        return
    }
    $UserPath = [Environment]::GetEnvironmentVariable("Path", "User")
    if (($UserPath -split ";") -notcontains $InstallDir) {
        if ([string]::IsNullOrEmpty($UserPath)) {
            $NewPath = $InstallDir
        }
        else {
            $NewPath = "$UserPath;$InstallDir"
        }
        [Environment]::SetEnvironmentVariable("Path", $NewPath, "User")
        Write-Host "Added $InstallDir to the user PATH. Open a new terminal to use ow."
    }
    else {
        Write-Host "$InstallDir is already in the user PATH."
    }
}

# Try the prebuilt binary from the latest GitHub release first.
$Downloaded = ""
$DownloadedTemp = Join-Path ([System.IO.Path]::GetTempPath()) ("ow-" + [guid]::NewGuid().ToString("N") + ".exe")
try {
    $Url = "https://github.com/ciao22king/OpenWork/releases/latest/download/ow-windows-x64.exe"
    Write-Host "Downloading ow-windows-x64.exe..."
    Invoke-WebRequest -Uri $Url -OutFile $DownloadedTemp -UseBasicParsing
    & $DownloadedTemp --version
    if ($LASTEXITCODE -eq 0) {
        $Downloaded = $DownloadedTemp
    }
}
catch {
    $Downloaded = ""
}
if (-not $Downloaded) {
    Remove-Item $DownloadedTemp -Force -ErrorAction SilentlyContinue
}
if ($Downloaded) {
    if ($env:OW_PREFIX) {
        $InstallDir = Join-Path $env:OW_PREFIX "bin"
    }
    else {
        $InstallDir = Join-Path $env:LOCALAPPDATA "Programs\OpenWork"
    }
    New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
    $InstallExe = Join-Path $InstallDir "ow.exe"
    Copy-Item $Downloaded $InstallExe -Force
    Remove-Item $Downloaded -Force -ErrorAction SilentlyContinue
    & $InstallExe --version
    if ($LASTEXITCODE -ne 0) {
        Fail "the installed ow.exe does not run."
    }
    Write-Host ""
    Write-Host "Installed $InstallExe"
    Set-OpenWorkPath $InstallDir
}
else {
Write-Host "Prebuilt download is not available; building from source."

# Find the source: next to this file, in the current folder, or download it.
$Root = ""
if ($PSScriptRoot -and (Test-Path (Join-Path $PSScriptRoot "Cargo.toml")) -and
    (Test-Path (Join-Path $PSScriptRoot "runner")) -and (Test-Path (Join-Path $PSScriptRoot "go"))) {
    $Root = $PSScriptRoot
}
if (-not $Root -and (Test-Path "Cargo.toml") -and (Test-Path "runner") -and (Test-Path "go")) {
    $Root = (Get-Location).Path
}
if (-not $Root) {
    $Ref = if ($env:OW_REF) { $env:OW_REF } else { "main" }
    $Cleanup = Join-Path ([System.IO.Path]::GetTempPath()) ("openwork-setup-" + [guid]::NewGuid().ToString("N"))
    New-Item -ItemType Directory -Path $Cleanup | Out-Null
    $Zip = Join-Path $Cleanup "openwork.zip"
    Write-Host "Downloading OpenWork ($Ref)..."
    try {
        Invoke-WebRequest -Uri "https://codeload.github.com/ciao22king/OpenWork/zip/$Ref" -OutFile $Zip
        Expand-Archive -Path $Zip -DestinationPath $Cleanup -Force
    }
    catch {
        Fail "could not download the source. Check the network and OW_REF."
    }
    $Root = Get-ChildItem -Path $Cleanup -Directory | Select-Object -First 1 -ExpandProperty FullName
    if (-not $Root) {
        Fail "the download did not contain the source."
    }
}
Set-Location $Root

if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    Fail "cargo is missing. Install Rust from https://rustup.rs and open a new terminal."
}
if (-not (Get-Command go -ErrorAction SilentlyContinue)) {
    Fail "go is missing. Install Go 1.21 or newer from https://go.dev/dl/."
}
$Gcc = Get-Command gcc -ErrorAction SilentlyContinue
if (-not $Gcc) {
    $Gcc = Get-Command x86_64-w64-mingw32-gcc -ErrorAction SilentlyContinue
}
if (-not $Gcc) {
    Fail "No MinGW C compiler found. Install MSYS2 with mingw-w64-x86_64-gcc and add C:\msys64\mingw64\bin to PATH."
}

$Target = "x86_64-pc-windows-gnu"
if (Get-Command rustup -ErrorAction SilentlyContinue) {
    $Installed = & rustup target list --installed
    if ($Installed -notcontains $Target) {
        Write-Host "Installing the $Target target..."
        & rustup target add $Target
        if ($LASTEXITCODE -ne 0) {
            Fail "rustup target add failed."
        }
    }
}
else {
    Write-Host "rustup not found. Make sure the $Target target and a GNU linker are installed."
}

Write-Host "Rust:  $(& rustc --version)"
Write-Host "Go:    $(& go version)"
Write-Host ""

Write-Host "Building the release runner..."
& cargo build --release --target $Target -p openwork-runner
if ($LASTEXITCODE -ne 0) {
    Fail "the build failed."
}

$Binary = Join-Path $Root "target\$Target\release\ow.exe"
if (-not (Test-Path $Binary)) {
    Fail "the build did not create $Binary."
}

Write-Host "Testing the new binary..."
& $Binary --version
if ($LASTEXITCODE -ne 0) {
    Fail "the new binary does not run."
}
& $Binary check (Join-Path $Root "examples\hello.ow")
if ($LASTEXITCODE -ne 0) {
    Fail "the new binary cannot check examples\hello.ow."
}
& $Binary run (Join-Path $Root "examples\hello.ow")
if ($LASTEXITCODE -ne 0) {
    Fail "the new binary cannot run examples\hello.ow."
}

$Sample = Join-Path ([System.IO.Path]::GetTempPath()) ("openwork-sample-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path $Sample | Out-Null
& $Binary compile (Join-Path $Root "sample") -o (Join-Path $Sample "sample.ow")
$Ok = $LASTEXITCODE -eq 0
if ($Ok) {
    & $Binary verify (Join-Path $Sample "sample.ow")
    $Ok = $LASTEXITCODE -eq 0
}
Remove-Item -Recurse -Force $Sample -ErrorAction SilentlyContinue
if (-not $Ok) {
    Fail "the certificate check failed."
}
Write-Host "The compiled sample matches its certificate."

if ($env:OW_PREFIX) {
    $InstallDir = Join-Path $env:OW_PREFIX "bin"
}
else {
    $InstallDir = Join-Path $env:LOCALAPPDATA "Programs\OpenWork"
}
New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
Copy-Item $Binary (Join-Path $InstallDir "ow.exe") -Force
$env:Path = "$env:Path;$InstallDir"

Write-Host ""
Write-Host "Installed $(Join-Path $InstallDir 'ow.exe')"
Set-OpenWorkPath $InstallDir

Set-Location $StartDir
if ($Cleanup) {
    Remove-Item -Recurse -Force $Cleanup -ErrorAction SilentlyContinue
}
}
