# Installs the latest voidcam release for the current user: irm <url of this file> | iex
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

$name = 'voidcam-windows-x86_64'
$base = 'https://github.com/skenarix-oss/voidcam/releases/latest/download'
$target = Join-Path $env:LOCALAPPDATA 'Programs\voidcam'
$temp = Join-Path ([IO.Path]::GetTempPath()) ('voidcam-' + [guid]::NewGuid())
New-Item -ItemType Directory $temp | Out-Null
try {
    $zip = Join-Path $temp "$name.zip"
    Invoke-WebRequest "$base/$name.zip" -OutFile $zip -UseBasicParsing
    Invoke-WebRequest "$base/SHA256SUMS.txt" -OutFile "$temp\sums.txt" -UseBasicParsing
    $want = ((Get-Content "$temp\sums.txt" | Where-Object { $_ -like "*$name.zip" }) -split '\s+')[0]
    if (-not $want -or (Get-FileHash $zip -Algorithm SHA256).Hash -ne $want) { throw 'The checksum of the download does not match.' }
    Expand-Archive $zip $temp
    New-Item -ItemType Directory -Force $target | Out-Null
    Copy-Item "$temp\$name\*" $target -Recurse -Force
} finally {
    Remove-Item $temp -Recurse -Force
}

$path = [Environment]::GetEnvironmentVariable('Path', 'User')
if (($path -split ';') -notcontains $target) {
    [Environment]::SetEnvironmentVariable('Path', (@($path, $target) | Where-Object { $_ }) -join ';', 'User')
}
if (($env:Path -split ';') -notcontains $target) { $env:Path += ";$target" }

Write-Host "voidcam installed in $target. Open a new terminal, then run: voidcam info"
if (-not (Get-Command ffmpeg -ErrorAction SilentlyContinue)) {
    Write-Host 'ffmpeg was not found. Install it with: winget install Gyan.FFmpeg'
}
