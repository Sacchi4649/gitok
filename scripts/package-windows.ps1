# Bangun Gitok.exe untuk Windows, lalu kemas ke dist/ untuk dirilis.
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

if ($env:OS -ne 'Windows_NT') {
    throw 'scripts/package-windows.ps1 hanya untuk Windows.'
}

Set-Location (Join-Path $PSScriptRoot '..')
$env:PATH = "$(Join-Path $env:USERPROFILE '.cargo\bin');$env:PATH"
# Jangan sampai membungkus binary lama bila Cargo punya target-dir lain.
$env:CARGO_TARGET_DIR = (Join-Path (Get-Location) 'target')

function Get-GitokVersionOutput([string]$Program) {
    $start = New-Object System.Diagnostics.ProcessStartInfo
    $start.FileName = $Program
    $start.Arguments = '--version'
    $start.RedirectStandardOutput = $true
    $start.RedirectStandardError = $true
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    $process = [System.Diagnostics.Process]::Start($start)
    $stdout = $process.StandardOutput.ReadToEnd()
    $stderr = $process.StandardError.ReadToEnd()
    $process.WaitForExit()
    if ($process.ExitCode -ne 0) {
        throw "Gitok.exe --version gagal: $stderr"
    }
    return $stdout.Trim()
}

function Get-PeSubsystem([string]$Program) {
    $bytes = [System.IO.File]::ReadAllBytes($Program)
    $pe = [BitConverter]::ToInt32($bytes, 0x3C)
    return [BitConverter]::ToUInt16($bytes, $pe + 24 + 68)
}

$stage = Join-Path ([System.IO.Path]::GetTempPath()) ([guid]::NewGuid().ToString())
New-Item -ItemType Directory -Path $stage | Out-Null
try {
    cargo build --release --locked -p gitok-app --features production
    if ($LASTEXITCODE -ne 0) {
        throw 'cargo build gagal.'
    }

    $built = Join-Path $env:CARGO_TARGET_DIR 'release\gitok.exe'
    $exe = Join-Path $stage 'Gitok.exe'
    Copy-Item $built $exe

    $versionLine = Select-String -Path Cargo.toml -Pattern '^version = "(.*)"' | Select-Object -First 1
    $version = $versionLine.Matches[0].Groups[1].Value
    $arch = switch ($env:PROCESSOR_ARCHITECTURE) {
        'AMD64' { 'x64' }
        'ARM64' { 'arm64' }
        default { $env:PROCESSOR_ARCHITECTURE.ToLowerInvariant() }
    }

    $dist = Join-Path (Get-Location) 'dist'
    New-Item -ItemType Directory -Path $dist -Force | Out-Null
    $zip = Join-Path $dist "Gitok-$version-windows-$arch.zip"
    if (Test-Path $zip) {
        Remove-Item $zip
    }
    Compress-Archive -Path $exe -DestinationPath $zip

    # Yang diunduh orang harus tetap bisa jalan, berkanal production, dan bernomor versi yang sama.
    $check = Join-Path $stage 'check'
    Expand-Archive -Path $zip -DestinationPath $check
    $packed = Join-Path $check 'Gitok.exe'
    $info = [System.Diagnostics.FileVersionInfo]::GetVersionInfo($packed)
    if ($info.ProductName -ne 'Gitok') {
        throw "ProductName di paket: $($info.ProductName)"
    }
    if ($info.ProductVersion -ne $version) {
        throw "ProductVersion di paket: $($info.ProductVersion)"
    }
    if ((Get-PeSubsystem $packed) -ne 2) {
        throw 'Paket Windows harus berupa aplikasi GUI, tanpa jendela konsol.'
    }
    $expected = "Gitok $version (local.gitok)"
    $actual = Get-GitokVersionOutput $packed
    if ($actual -ne $expected) {
        throw "Versi di paket: $actual"
    }
    Write-Output "Packed: $zip"
}
finally {
    Remove-Item -Recurse -Force $stage -ErrorAction SilentlyContinue
}
