<#
  Packages the Windows build (run on Windows, e.g. the windows-latest CI runner):
    dist/girocrab-windows-x86_64.zip           portable: girocrab.exe + girocrab-mcp.exe + VERSION.txt + THIRD_PARTY_NOTICES.md + README-Windows.txt
    dist/girocrab-windows-x86_64-setup.exe     Inno Setup installer (Start Menu shortcut, uninstaller, version info)
    dist/SHA256SUMS.txt

  Usage: pwsh scripts/package-windows.ps1 [-Version 0.7.5] [-OutDir dist]
  Expects `cargo build --release --manifest-path GiroCrabWindows/Cargo.toml` to have run.
  The binaries are NOT code-signed (see docs/windows.md, "SmartScreen").
#>
param(
    [string]$Version = "",
    [string]$OutDir = "dist"
)
$ErrorActionPreference = "Stop"
$root = Resolve-Path (Join-Path $PSScriptRoot "..")
Set-Location $root

if (-not $Version) {
    $m = Select-String -Path "GiroCrabWindows/Cargo.toml" -Pattern '^version\s*=\s*"([^"]+)"' | Select-Object -First 1
    $Version = $m.Matches[0].Groups[1].Value
}
$Version = $Version.TrimStart("v")
$VersionLabel = $Version
if ($Version -notmatch '^\d+\.\d+\.\d+$') {
    # tags such as 0.7.5-nightly.3: Inno Setup wants a numeric version, the zip name stays fixed
    $Version = ($Version -replace '^(\d+\.\d+\.\d+).*$', '$1')
}

$exe = "GiroCrabWindows/target/release/girocrab.exe"
if (-not (Test-Path $exe)) { throw "$exe not found: run cargo build --release first" }

# The Windows app links the adapter library. Build the stdio executable from the
# root workspace here so CI, nightlies and releases all ship the same pair.
cargo build --release --locked -p girocrab-mcp --bin girocrab-mcp --target-dir GiroCrabWindows/target
if ($LASTEXITCODE -ne 0) { throw "girocrab-mcp build failed ($LASTEXITCODE)" }
$mcp = "GiroCrabWindows/target/release/girocrab-mcp.exe"
if (-not (Test-Path -LiteralPath $mcp -PathType Leaf)) { throw "$mcp not found" }

$out = Join-Path $root $OutDir
$stage = Join-Path $out "stage"
Remove-Item $out -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $stage | Out-Null

Copy-Item -LiteralPath $exe, $mcp -Destination $stage
Copy-Item "THIRD_PARTY_NOTICES.md" $stage
Copy-Item "GiroCrabWindows/packaging/README-Windows.txt" $stage

# Build-Ausweis: die erste Rückfrage im Fehlerbericht ist "welcher Stand?". Die Zeile aus dem
# Protokoll ("app: start v0.9.0 ...") nennt die Version, hier stehen zusätzlich Commit und Bauzeit.
$commit = ""
if ($env:GITHUB_SHA -and $env:GITHUB_SHA.Length -ge 8) {
    $commit = $env:GITHUB_SHA.Substring(0, 8)
} else {
    # Ohne Git (oder ohne Arbeitskopie) ist das kein Fehler: der Ausweis steht dann als
    # "unbekannt" da. Mit $ErrorActionPreference = "Stop" würde der Aufruf sonst die
    # Paketierung abbrechen, nachdem das Ausgabeverzeichnis schon geleert ist.
    $commit = try { (git rev-parse --short=8 HEAD 2>$null) } catch { "" }
}
if (-not $commit) { $commit = "unbekannt" }
# Bei pull_request ist GITHUB_SHA der Zusammenführungs-Commit (refs/pull/N/merge); die Referenz
# macht ihn auffindbar, statt eine Nummer zu nennen, die in keinem Zweig steht.
$ref = if ($env:GITHUB_REF) { $env:GITHUB_REF } else { "lokal" }
@(
    "GiroCrab für Windows"
    ""
    "Version: $VersionLabel"
    "Commit:  $commit"
    "Ref:     $ref"
    "Gebaut:  $((Get-Date).ToUniversalTime().ToString("yyyy-MM-dd HH:mm")) UTC"
    ""
    "Protokoll: %LOCALAPPDATA%\GiroCrab\girocrab.log"
) | Set-Content -Path (Join-Path $stage "VERSION.txt") -Encoding utf8

# Keep the adapter next to the app at the root of the portable zip.
$zip = Join-Path $out "girocrab-windows-x86_64.zip"
Compress-Archive -Path (Join-Path $stage "*") -DestinationPath $zip
Write-Host "wrote $zip"

# installer
Copy-Item "LICENSE" $stage
$iscc = (Get-Command iscc -ErrorAction SilentlyContinue).Source
if (-not $iscc) {
    foreach ($p in @("${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe", "$env:ProgramFiles\Inno Setup 6\ISCC.exe")) {
        if (Test-Path $p) { $iscc = $p; break }
    }
}
if (-not $iscc) {
    Write-Host "Inno Setup not found, installing via Chocolatey"
    choco install innosetup -y --no-progress | Out-Host
    $iscc = "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe"
}
if (-not (Test-Path $iscc)) { throw "ISCC.exe not found" }
& $iscc "/DAppVersion=$Version" "/DSourceDir=$stage" "/DOutputDir=$out" "/Qp" "GiroCrabWindows/packaging/girocrab.iss"
if ($LASTEXITCODE -ne 0) { throw "iscc failed ($LASTEXITCODE)" }

Remove-Item $stage -Recurse -Force
Get-ChildItem $out -File | Where-Object { $_.Name -ne "SHA256SUMS.txt" } | ForEach-Object {
    "{0}  {1}" -f (Get-FileHash $_.FullName -Algorithm SHA256).Hash.ToLower(), $_.Name
} | Set-Content (Join-Path $out "SHA256SUMS.txt")
Get-Content (Join-Path $out "SHA256SUMS.txt")
