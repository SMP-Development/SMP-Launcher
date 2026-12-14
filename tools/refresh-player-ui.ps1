# Rebuilds dist\SMP.exe: the HTML panels of the gamemode (server-ui\ in the bundle) and,
# optionally, the launcher, the SMP version manifest and the release index address.
# Everything else in the bundle (game runtime, SHVI unless -Plugin, -Core or -Natives, adapter unless -Adapter, service) is taken unchanged from the
# current dist\SMP.exe, so this needs neither the closed SMP workspace nor a game build.
#   powershell -ExecutionPolicy Bypass -File tools\refresh-player-ui.ps1 [-Ui ..\absolute-rp\ui]
#       [-Launcher target\release\smp-launcher.exe] [-Plugin smp-world.asi] [-Core shvi_core.dll -Natives native_table_full.json -Module playtest_entry.pyd] [-Adapter FOLDER] [-Version 0.3.0] [-ReleasesUrl https://…/releases.json]
#       [-Files FOLDER [-AllowNew]] [-Remove darner,neptune] [-RemoveFiles server-ca.crt]
param(
    [string]$Ui = "",          # default: ..\absolute-rp\ui next to this repository
    [string]$Player = "",      # default: dist\SMP.exe
    [string]$Out = "",         # default: overwrite -Player
    [string]$Launcher = "",    # a built smp-launcher.exe to put into the bundle
    [string]$Plugin = "",      # a built smp-world.asi (SMP adapters/gta6/shvi) to put into the bundle
    [string]$Core = "",        # a built shvi_core.dll (SMP work/empty-map/scripthook-owner-queue)
    [string]$Natives = "",     # its native table for title build 1794606036
    [string]$Module = "",      # playtest_entry.pyd that pins the hash of that shvi_core.dll
    [string]$Adapter = "",     # a folder with rebuilt *.pyd of SMP adapters/gta6; only the files in it are replaced
    [string]$Version = "",     # writes smp-version.json for the native service
    [string]$ReleasesUrl = "", # writes releases-url.txt: where the launcher looks for SMP versions
    [string]$ServerAddress = "", # writes server-address.txt: the default server, IPv4:port
    [string]$ServerCa = "",    # writes server-ca.crt: the CA that signed that server's certificate (PEM)
    [string]$Files = "",       # a folder laid out like the bundle (app\work\...\x.pyd): each file replaces the entry at its path
    [switch]$AllowNew,         # -Files may also add entries the bundle does not have yet
    [string]$Remove = "",      # top-level bundle folders to drop, comma-separated (runtimes SMP no longer offers)
    [string]$RemoveFiles = ""  # single bundle entries to drop, comma-separated paths with "/"
)
$ErrorActionPreference = "Stop"
# Windows PowerShell 5.1 has no $PSScriptRoot in parameter defaults.
$repo = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
if (-not $Ui) { $Ui = Join-Path $repo "..\absolute-rp\ui" }
if (-not $Player) { $Player = Join-Path $repo "dist\SMP.exe" }
if (-not $Out) { $Out = $Player }
$Ui = (Resolve-Path $Ui).Path
$Player = (Resolve-Path $Player).Path
if ($Launcher) { $Launcher = (Resolve-Path $Launcher).Path }
if ($Plugin) { $Plugin = (Resolve-Path $Plugin).Path }
# The client refuses a core its own module does not name, and natives bind by the names of the table.
if (@($Core, $Natives, $Module | Where-Object { $_ }).Count -notin 0, 3) { throw "-Core, -Natives and -Module go together." }
if ($Core) {
    $Core = (Resolve-Path $Core).Path; $Natives = (Resolve-Path $Natives).Path; $Module = (Resolve-Path $Module).Path
    $coreHash = (Get-FileHash -Algorithm SHA256 $Core).Hash.ToLower()
    if (-not [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($Module)).Contains($coreHash)) { throw "$Module does not name $Core ($coreHash)." }
}
if ($Adapter) {
    $adapterModules = @(Get-ChildItem -LiteralPath $Adapter -File -Filter "*.pyd")
    if (-not $adapterModules) { throw "$Adapter has no .pyd files." }
}
if ($Files) {
    $Files = (Resolve-Path $Files).Path
    $overlay = @(Get-ChildItem -LiteralPath $Files -Recurse -File)
    if (-not $overlay) { throw "$Files has no files." }
    if ($Core -and ($overlay | Where-Object { $_.FullName.Substring($Files.Length + 1).Replace("\", "/") -eq "app/playtest_entry.pyd" })) {
        throw "Give playtest_entry.pyd either with -Module or in -Files, not both."
    }
}
$removed = @($Remove.Split(",") | ForEach-Object { $_.Trim() } | Where-Object { $_ })
foreach ($folder in $removed) {
    if ($folder -notmatch '^[A-Za-z0-9._-]+$' -or $folder -in "app", "python", "shvi", "server-ui", "licenses", "larp", "victory") { throw "Refusing to remove $folder." }
}
if ($Version -and $Version -notmatch '^\d{1,6}\.\d{1,6}\.\d{1,6}$') { throw "Version must be major.minor.patch: $Version" }
if ($ReleasesUrl -and $ReleasesUrl -notmatch '^https://') { throw "The release index must be an https:// address." }
if ($ServerAddress -and $ServerAddress -notmatch '^\d{1,3}(\.\d{1,3}){3}:\d{1,5}$') { throw "The server address must be IPv4:port: $ServerAddress" }
if ([bool]$ServerAddress -ne [bool]$ServerCa) { throw "-ServerAddress and -ServerCa go together." }
if ($ServerCa) {
    $ServerCa = (Resolve-Path $ServerCa).Path
    $caText = [IO.File]::ReadAllText($ServerCa)
    if ($caText -notmatch '-----BEGIN CERTIFICATE-----') { throw "$ServerCa is not a PEM certificate." }
}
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
    function Set-Entry([string]$name, [string]$text) {
        $existing = $zip.GetEntry($name)
        if ($existing) { $existing.Delete() }
        $writer = New-Object IO.StreamWriter(($zip.CreateEntry($name)).Open(), (New-Object Text.UTF8Encoding($false)))
        try { $writer.Write($text) } finally { $writer.Dispose() }
    }
    try {
        $libraryRoot = (Join-Path $Ui '_images') + [IO.Path]::DirectorySeparatorChar
        $streamed = @()
        foreach ($manifest in Get-ChildItem -LiteralPath $Ui -Recurse -File -Filter 'panel.json') {
            if ($manifest.FullName.StartsWith($libraryRoot,[StringComparison]::OrdinalIgnoreCase)) { continue }
            $panel = Get-Content -Raw -Encoding utf8 -LiteralPath $manifest.FullName | ConvertFrom-Json
            if ($panel.streamImages -is [bool] -and $panel.streamImages) {
                $streamed += (Join-Path $manifest.DirectoryName 'img') + [IO.Path]::DirectorySeparatorChar
            }
        }
        $old = @($zip.Entries | Where-Object { $_.FullName -like "server-ui/*" })
        foreach ($entry in $old) { $entry.Delete() }
        $added = 0
        foreach ($f in Get-ChildItem $Ui -Recurse -File) {
            if ($f.FullName.StartsWith($libraryRoot,[StringComparison]::OrdinalIgnoreCase)) { continue }
            if ($f.Extension -eq ".md") { continue }   # notes for developers, not panel files
            if ($f.Extension -eq ".png" -and ($streamed | Where-Object { $f.FullName.StartsWith($_,[StringComparison]::OrdinalIgnoreCase) })) { continue }
            $name = "server-ui/" + $f.FullName.Substring($Ui.Length + 1).Replace("\", "/")
            [IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $f.FullName, $name, [IO.Compression.CompressionLevel]::Optimal) | Out-Null
            $added++
        }
        Write-Host "server-ui: replaced $($old.Count) files with $added from $Ui"
        if ($Launcher) {
            $zip.GetEntry("smp-launcher.exe").Delete()
            [IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $Launcher, "smp-launcher.exe", [IO.Compression.CompressionLevel]::Optimal) | Out-Null
            Write-Host "smp-launcher.exe: $Launcher"
        }
        $parts = [ordered]@{
            "shvi/plugins/smp-world.asi" = $Plugin
            "shvi/shvi_core.dll" = $Core
            "shvi/natives/1794606036.json" = $Natives
            "app/playtest_entry.pyd" = $Module
        }
        if ($Adapter) {
            foreach ($f in $adapterModules) { $parts["app/work/SMP-Absolute-RP/smp/adapters/gta6/$($f.Name)"] = $f.FullName }
        }
        foreach ($name in $parts.Keys) {
            if (-not $parts[$name]) { continue }
            $existing = $zip.GetEntry($name)
            if (-not $existing) { throw "$Player has no $name." }
            $existing.Delete()
            [IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $parts[$name], $name, [IO.Compression.CompressionLevel]::Optimal) | Out-Null
            Write-Host "${name}: $($parts[$name])"
        }
        if ($Files) {
            foreach ($f in $overlay) {
                $name = $f.FullName.Substring($Files.Length + 1).Replace("\", "/")
                $existing = $zip.GetEntry($name)
                if (-not $existing -and -not $AllowNew) { throw "$Player has no $name." }
                if ($name -eq "app/playtest_entry.pyd" -and -not $Core) {
                    # The module pins the core: it must name the one the bundle carries.
                    $sha = [Security.Cryptography.SHA256]::Create()
                    $stream = $zip.GetEntry("shvi/shvi_core.dll").Open()
                    try { $bundledCore = ([BitConverter]::ToString($sha.ComputeHash($stream)) -replace "-", "").ToLower() } finally { $stream.Dispose() }
                    if (-not [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($f.FullName)).Contains($bundledCore)) {
                        throw "$($f.FullName) does not name the bundled shvi_core.dll ($bundledCore)."
                    }
                }
                if ($existing) { $existing.Delete() }
                [IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $f.FullName, $name, [IO.Compression.CompressionLevel]::Optimal) | Out-Null
                Write-Host "${name}: $($f.FullName)"
            }
        }
        foreach ($folder in $removed) {
            $gone = @($zip.Entries | Where-Object { $_.FullName.StartsWith("$folder/") })
            if (-not $gone) { throw "$Player has no $folder/." }
            foreach ($entry in $gone) { $entry.Delete() }
            Write-Host "${folder}/: removed $($gone.Count) files"
        }
        foreach ($name in @($RemoveFiles.Split(",") | ForEach-Object { $_.Trim() } | Where-Object { $_ })) {
            $existing = $zip.GetEntry($name)
            if (-not $existing) { throw "$Player has no $name." }
            $existing.Delete()
            Write-Host "${name}: removed"
        }
        if ($Version) {
            # Validate the final archive, including overlays and removals. A
            # version bump must never switch a native player to the old host.
            if (-not $zip.GetEntry("smp-service.exe")) {
                throw "-Version requires smp-service.exe in the player root."
            }
            $marker = [ordered]@{version=$Version; service=@("smp-service.exe")} | ConvertTo-Json -Compress
            Set-Entry "smp-version.json" $marker
            Write-Host "smp-version.json: SMP $Version"
        }
        if ($ReleasesUrl) {
            Set-Entry "releases-url.txt" $ReleasesUrl
            Write-Host "releases-url.txt: $ReleasesUrl"
        }
        if ($ServerAddress) {
            # The client trusts server-ca.crt only for this address (SMP_PUBLIC_ENDPOINT).
            Set-Entry "server-address.txt" ($ServerAddress + "`n")
            Set-Entry "server-ca.crt" $caText
            Write-Host "server-address.txt: $ServerAddress, server-ca.crt: $ServerCa"
        }
    } finally { $zip.Dispose() }

    # File properties and the version in "Installed apps": the launcher version.
    if ((Get-Content -Raw (Join-Path $repo "Cargo.toml")) -notmatch '(?m)^version = "(\d+\.\d+\.\d+)"') { throw "No version in Cargo.toml" }
    $info = Join-Path $work "AssemblyInfo.cs"
    "using System.Reflection;`n[assembly: AssemblyVersion(`"$($Matches[1]).0`")]`n[assembly: AssemblyProduct(`"SMP Launcher`")]`n[assembly: AssemblyTitle(`"SMP Launcher`")]" |
        Out-File -Encoding utf8 $info

    # Same launcher source; the assembly name stays SMP-Client as in the published player.
    $exe = Join-Path $work "SMP-Client.exe"
    $icon = Join-Path $repo "icons\icon.ico"
    & $csc /nologo /target:winexe /platform:x64 /optimize+ "/out:$exe" "/win32icon:$icon" `
        "/resource:$zipPath,client.zip" /reference:System.IO.Compression.dll /reference:System.Windows.Forms.dll `
        (Join-Path $repo "tools\PortableLauncher.cs") $info
    if ($LASTEXITCODE -ne 0) { throw "csc failed ($LASTEXITCODE)" }
    # The SMP release builder opens SMP.exe as a zip, and zip readers look for the end of the archive
    # in the last 64 KB only. Metadata and the icon follow it, so a larger wrapper or icon breaks that.
    $bytes = [IO.File]::ReadAllBytes($exe)
    $end = $bytes.Length - 22
    while ($end -ge 0 -and -not ($bytes[$end] -eq 0x50 -and $bytes[$end + 1] -eq 0x4B -and $bytes[$end + 2] -eq 5 -and $bytes[$end + 3] -eq 6)) {
        if ($bytes.Length - $end -gt 65557) { throw "More than 64 KB follow the bundled archive: shrink the icon or the wrapper." }
        $end--
    }
    Copy-Item -Force $exe $Out
    Write-Host "Player: $Out ($([math]::Round((Get-Item $Out).Length / 1MB, 1)) MB)"
} finally { Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue }
