# Rebuilds dist\SMP.exe with the HTML panels of the gamemode (server-ui\ in the player bundle).
# Everything else in the bundle (game runtime, SHVI, adapter, service) is taken unchanged from the
# current dist\SMP.exe, so this needs neither the closed SMP workspace nor a game build.
#   powershell -ExecutionPolicy Bypass -File tools\refresh-player-ui.ps1 [-Ui ..\Absolute-RP\ui]
param(
    [string]$Ui = "",       # default: ..\Absolute-RP\ui next to this repository
    [string]$Player = "",   # default: dist\SMP.exe
    [string]$Out = ""       # default: overwrite -Player
)
$ErrorActionPreference = "Stop"
# Windows PowerShell 5.1 has no $PSScriptRoot in parameter defaults.
$repo = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
if (-not $Ui) { $Ui = Join-Path $repo "..\Absolute-RP\ui" }
if (-not $Player) { $Player = Join-Path $repo "dist\SMP.exe" }
if (-not $Out) { $Out = $Player }
$Ui = (Resolve-Path $Ui).Path
$Player = (Resolve-Path $Player).Path
$csc = Join-Path $env:WINDIR "Microsoft.NET\Framework64\v4.0.30319\csc.exe"
if (-not (Test-Path $csc)) { throw "C# compiler of .NET Framework 4 not found: $csc" }

$work = Join-Path ([IO.Path]::GetTempPath()) ("smp-player-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory $work | Out-Null
try {
    # The bundle is the "client.zip" manifest resource of the current player.
    $assembly = [Reflection.Assembly]::Load([IO.File]::ReadAllBytes($Player))
    $zipPath = Join-Path $work "client.zip"
    $source = $assembly.GetManifestResourceStream("client.zip")
    if (-not $source) { throw "$Player has no client.zip resource." }
    $file = [IO.File]::Create($zipPath)
    try { $source.CopyTo($file) } finally { $file.Close(); $source.Close() }

    Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem
    $zip = [IO.Compression.ZipFile]::Open($zipPath, [IO.Compression.ZipArchiveMode]::Update)
    try {
        $old = @($zip.Entries | Where-Object { $_.FullName -like "server-ui/*" })
        foreach ($entry in $old) { $entry.Delete() }
        $added = 0
        foreach ($f in Get-ChildItem $Ui -Recurse -File) {
            if ($f.Extension -eq ".md") { continue }   # notes for developers, not panel files
            $name = "server-ui/" + $f.FullName.Substring($Ui.Length + 1).Replace("\", "/")
            [IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $f.FullName, $name, [IO.Compression.CompressionLevel]::Optimal) | Out-Null
            $added++
        }
    } finally { $zip.Dispose() }
    Write-Host "server-ui: replaced $($old.Count) files with $added from $Ui"

    # Same launcher source; the assembly name stays SMP-Client as in the published player.
    $exe = Join-Path $work "SMP-Client.exe"
    $icon = Join-Path $repo "icons\icon.ico"
    & $csc /nologo /target:winexe /platform:x64 /optimize+ "/out:$exe" "/win32icon:$icon" `
        "/resource:$zipPath,client.zip" /reference:System.IO.Compression.dll /reference:System.Windows.Forms.dll `
        (Join-Path $repo "tools\PortableLauncher.cs")
    if ($LASTEXITCODE -ne 0) { throw "csc failed ($LASTEXITCODE)" }
    Copy-Item -Force $exe $Out
    Write-Host "Player: $Out ($([math]::Round((Get-Item $Out).Length / 1MB, 1)) MB)"
} finally { Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue }
