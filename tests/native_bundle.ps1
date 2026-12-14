# Windows PowerShell, .NET Framework 4. Never runs the generated player.
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem
$refresh = Join-Path $PSScriptRoot '..\tools\refresh-player-ui.ps1'
$csc = Join-Path $env:WINDIR 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
$root = (Get-Item -LiteralPath ([IO.Path]::GetTempPath())).FullName
$scratch = (New-Item -ItemType Directory -Path (Join-Path $root ('smp-manifest-' + [guid]::NewGuid().ToString('N')))).FullName
try {
    $ui = (New-Item -ItemType Directory -Path (Join-Path $scratch 'ui')).FullName
    [IO.File]::WriteAllText((Join-Path $ui 'index.html'), 'local fixture')
    $source = Join-Path $scratch 'fixture.cs'
    [IO.File]::WriteAllText($source, 'public class Fixture {}')
    $archive = Join-Path $scratch 'client.zip'
    $player = Join-Path $scratch 'fixture.dll'
    $out = Join-Path $scratch 'test.exe'
    $zip = [IO.Compression.ZipFile]::Open($archive, [IO.Compression.ZipArchiveMode]::Create)
    try {
        $stream = $zip.CreateEntry('smp-service.exe').Open()
        try { $stream.WriteByte(42) } finally { $stream.Dispose() }
    } finally { $zip.Dispose() }
    & $csc /nologo /target:library "/out:$player" "/resource:$archive,client.zip" $source
    if ($LASTEXITCODE) { throw 'Fixture compile failed.' }
    & $refresh -Player $player -Ui $ui -Out $out -Version 1.2.3
    $app = [Reflection.Assembly]::Load([IO.File]::ReadAllBytes($out))
    $zip = [IO.Compression.ZipArchive]::new($app.GetManifestResourceStream('client.zip'))
    try {
        $reader = [IO.StreamReader]::new($zip.GetEntry('smp-version.json').Open())
        try { $manifest = $reader.ReadToEnd() | ConvertFrom-Json } finally { $reader.Dispose() }
        if ($manifest.version -ne '1.2.3' -or $manifest.service -isnot [array] -or
            $manifest.service.Count -ne 1 -or $manifest.service[0] -cne 'smp-service.exe' -or
            $zip.GetEntry($manifest.service[0]).Length -ne 1) {
            throw 'The packaged command does not select the bundled native service.'
        }
    } finally { $zip.Dispose() }
    $invalid = Join-Path $scratch 'invalid.exe'
    try {
        & $refresh -Player $player -Ui $ui -Out $invalid -Version 1.2.4 -RemoveFiles smp-service.exe
        throw 'Packaging succeeded without the service.'
    } catch {
        if ($_.Exception.Message -notlike '*requires smp-service.exe*') { throw }
    }
    if (Test-Path -LiteralPath $invalid) { throw 'Incomplete player written.' }
    Write-Output 'Native player manifest checks passed.'
} finally {
    $target = Get-Item -LiteralPath $scratch
    if ($target.Parent.FullName.TrimEnd('\') -eq $root.TrimEnd('\') -and
        $target.Name -match '^smp-manifest-[0-9a-f]{32}$' -and !($target.Attributes -band 1024)) {
        Remove-Item -LiteralPath $target.FullName -Recurse -Force
    }
}
