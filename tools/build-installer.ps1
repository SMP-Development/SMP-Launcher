# Builds SMP-Setup.exe: the installer with a finished SMP.exe inside (tools\Installer.cs).
#   powershell -ExecutionPolicy Bypass -File tools\build-installer.ps1 [-Player dist\SMP.exe] [-Out dist\SMP-Setup.exe]
# Run it after refresh-player-ui.ps1: the installer takes its version from Cargo.toml as well and
# refuses a player of another version, so "Installed apps" and the update feed agree.
param(
    [string]$Player = "",  # default: dist\SMP.exe
    [string]$Out = ""      # default: SMP-Setup.exe next to the player
)
$ErrorActionPreference = "Stop"
$repo = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
if (-not $Player) { $Player = Join-Path $repo "dist\SMP.exe" }
$Player = (Resolve-Path $Player).Path
if (-not $Out) { $Out = Join-Path (Split-Path $Player) "SMP-Setup.exe" }
$csc = Join-Path $env:WINDIR "Microsoft.NET\Framework64\v4.0.30319\csc.exe"
if (-not (Test-Path $csc)) { throw "C# compiler of .NET Framework 4 not found: $csc" }
if ((Get-Content -Raw (Join-Path $repo "Cargo.toml")) -notmatch '(?m)^version = "(\d+\.\d+\.\d+)"') { throw "No version in Cargo.toml" }
$version = $Matches[1]
$packed = [Reflection.AssemblyName]::GetAssemblyName($Player).Version.ToString(3)
if ($packed -ne $version) { throw "$Player is version $packed, Cargo.toml says $version. Rebuild the player first." }

$work = Join-Path ([IO.Path]::GetTempPath()) ("smp-setup-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory $work | Out-Null
try {
    $info = Join-Path $work "AssemblyInfo.cs"
    "using System.Reflection;`n[assembly: AssemblyVersion(`"$version.0`")]`n[assembly: AssemblyProduct(`"SMP Launcher`")]`n[assembly: AssemblyTitle(`"SMP Launcher Setup`")]" |
        Out-File -Encoding utf8 $info
    $exe = Join-Path $work "SMP-Setup.exe"
    & $csc /nologo /target:winexe /platform:x64 /optimize+ /debug- /main:Installer "/out:$exe" "/win32icon:$(Join-Path $repo 'icons\icon.ico')" `
        "/resource:$Player,SMP.exe" /reference:System.IO.Compression.dll /reference:System.Windows.Forms.dll /reference:System.Drawing.dll `
        (Join-Path $repo "tools\Installer.cs") (Join-Path $repo "tools\PortableLauncher.cs") $info
    if ($LASTEXITCODE -ne 0) { throw "csc failed ($LASTEXITCODE)" }
    Copy-Item -Force $exe $Out
    Write-Host "Installer: $Out, version $version ($([math]::Round((Get-Item $Out).Length / 1MB, 1)) MB)"
} finally { Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue }
