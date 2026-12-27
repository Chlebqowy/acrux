# Builds and installs Acrux AI from this checkout, for the current user, on Windows 10/11.
# Linux and macOS: install.sh. Phones and tablets: Acrux is desktop only, use Orbit instead
# (https://chlebqowy.github.io/orbit/).
#
#   powershell -ExecutionPolicy Bypass -File install.ps1 [-Testing] [-Yes] [-DryRun] [-Uninstall]
#     -Testing  Acrux Testing instead: a separate app next to Acrux, with its own settings
[CmdletBinding()]
param([switch]$Testing, [switch]$Yes, [switch]$DryRun, [switch]$Uninstall)

$ErrorActionPreference = 'Stop'
$app = 'acrux-ai'
$name = 'Acrux AI'
$buildArgs = @('--bin', 'acrux-ai')
if ($Testing) {
    $app = 'acrux-ai-testing'
    $name = 'Acrux AI Testing'
    $buildArgs = @('--features', 'testing', '--bin', $app)
}
$minRust = [version]'1.95'
$here = $PSScriptRoot
$dest = Join-Path $env:LOCALAPPDATA "Programs\$app"
$shortcut = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\$name.lnk"

function Say($text) { Write-Host "[Acrux] $text" }
function Stop-With($text) { Write-Host "[Acrux] $text" -ForegroundColor Red; exit 1 }
function Confirm-Step($question) {
    if ($Yes -or $DryRun) { return $true }
    return (Read-Host "[Acrux] $question [y/N]") -match '^[yY]'
}
function Invoke-Step([string]$what, [scriptblock]$block) {
    if ($DryRun) { Write-Host "  + $what" } else { & $block }
}

if ($PSVersionTable.PSEdition -eq 'Core' -and -not $IsWindows) {
    Stop-With 'This script is for Windows. On Linux and macOS run ./install.sh (phones: get Orbit, https://chlebqowy.github.io/orbit/).'
}

if ($Uninstall) {
    Invoke-Step "remove $dest" { if (Test-Path $dest) { Remove-Item -Recurse -Force $dest } }
    Invoke-Step "remove $shortcut" { if (Test-Path $shortcut) { Remove-Item -Force $shortcut } }
    Say "Removed. Your settings stay in the $app config folder."
    exit 0
}

if ([Environment]::OSVersion.Version.Major -lt 10) { Stop-With 'Windows 10 or newer is needed.' }
$arch = if ($env:PROCESSOR_ARCHITEW6432) { $env:PROCESSOR_ARCHITEW6432 } else { $env:PROCESSOR_ARCHITECTURE }
if ($arch -notin 'AMD64', 'ARM64') { Stop-With "Unsupported processor ${arch}: Acrux supports x86_64 and ARM64." }

# The MSVC linker (Rust's default toolchain on Windows needs it).
$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
$component = if ($arch -eq 'ARM64') { 'Microsoft.VisualStudio.Component.VC.Tools.ARM64' } else { 'Microsoft.VisualStudio.Component.VC.Tools.x86.x64' }
$hasMsvc = (Test-Path $vswhere) -and (& $vswhere -latest -products '*' -requires $component -property installationPath)
$winget = Get-Command winget -ErrorAction SilentlyContinue
if (-not $hasMsvc) {
    $manual = 'Install "Visual Studio Build Tools" with "Desktop development with C++" (https://aka.ms/vs/17/release/vs_BuildTools.exe), then run this again.'
    if (-not $winget -or -not (Confirm-Step 'The Microsoft C++ build tools are missing. Install them with winget (a few GB)?')) { Stop-With $manual }
    Invoke-Step 'winget install Microsoft.VisualStudio.2022.BuildTools' {
        winget install --id Microsoft.VisualStudio.2022.BuildTools -e --accept-source-agreements --accept-package-agreements `
            --override "--passive --wait --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended --add $component"
        if ($LASTEXITCODE -ne 0) { Stop-With $manual }
    }
}

# Rust.
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
function Test-Rust {
    if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) { return $false }
    return (cargo --version) -match 'cargo (\d+\.\d+)' -and [version]$Matches[1] -ge $minRust
}
if (-not (Test-Rust)) {
    if (Get-Command rustup -ErrorAction SilentlyContinue) {
        if (-not (Confirm-Step "Rust $minRust+ is needed. Update the stable toolchain with rustup?")) { Stop-With 'Update Rust, then run this again.' }
        Invoke-Step 'rustup toolchain install stable' { rustup toolchain install stable --profile minimal }
        $env:RUSTUP_TOOLCHAIN = 'stable'
    } else {
        $manual = "Install Rust $minRust+ from https://rustup.rs, then run this again."
        if (-not $winget -or -not (Confirm-Step "Rust is needed. Install rustup with winget?")) { Stop-With $manual }
        Invoke-Step 'winget install Rustlang.Rustup' {
            winget install --id Rustlang.Rustup -e --accept-source-agreements --accept-package-agreements
            if ($LASTEXITCODE -ne 0) { Stop-With $manual }
        }
    }
    if (-not $DryRun -and -not (Test-Rust)) { Stop-With "Rust $minRust+ is still not available. Open a new terminal and run this again." }
}

Say 'Building (this takes a while the first time)...'
Invoke-Step "cargo build --release --locked $buildArgs" {
    cargo build --release --locked @buildArgs --manifest-path (Join-Path $here 'Cargo.toml') --target-dir (Join-Path $here 'target')
    if ($LASTEXITCODE -ne 0) { Stop-With 'The build failed (see above).' }
}

Invoke-Step "install into $dest and add a Start menu shortcut" {
    New-Item -ItemType Directory -Force $dest | Out-Null
    $exe = Join-Path $dest "$app.exe"
    # A running program can't be overwritten, only renamed. Earlier ones go once they have exited.
    Get-ChildItem $dest -Filter '*.old' | Remove-Item -Force -ErrorAction SilentlyContinue
    try {
        if (Test-Path $exe) { Move-Item -Force $exe "$exe.$PID.old" }
        Copy-Item -Force (Join-Path $here "target\release\$app.exe") $exe
    } catch { Stop-With 'Could not replace the program. Close Acrux and run this again.' }
    $link = (New-Object -ComObject WScript.Shell).CreateShortcut($shortcut)
    $link.TargetPath = Join-Path $dest "$app.exe"
    $link.WorkingDirectory = $env:USERPROFILE
    $link.Description = $name
    $link.Save()
}
Invoke-Step 'restart a running Acrux once it is idle' { & (Join-Path $dest "$app.exe") --restart }
Say "Installed. Start '$name' from the Start menu."
