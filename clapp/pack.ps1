# Builds LightCraft for Windows and packs it as a clapp: clapp/out/com.breksos.lightcraft-windows-x64.clapp.
param(
    # The cargo profile to build and take the programs from.
    [string]$CargoProfile = 'release',
    [switch]$SkipBuild,
    # Parallel build jobs; 0 leaves cargo's default.
    [int]$Jobs = 0
)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
if (-not $SkipBuild) {
    Push-Location $root
    try {
        $extra = if ($Jobs -gt 0) { @('-j', $Jobs) } else { @() }
        cargo build --locked --profile $CargoProfile -p lightcraft -p lightcraft-agent @extra
    } finally { Pop-Location }
    if ($LASTEXITCODE -ne 0) { throw 'the build failed' }
}
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'target' }
$built = Join-Path $target $CargoProfile

# The folder that becomes the package: only what is listed here goes in.
$pkg = Join-Path $PSScriptRoot 'pkg'
if (Test-Path $pkg) { Remove-Item $pkg -Recurse -Force }
foreach ($dir in 'bin', 'assets', 'licenses') { [void](New-Item -ItemType Directory -Force (Join-Path $pkg $dir)) }
Copy-Item (Join-Path $PSScriptRoot 'clatch.json') $pkg
Copy-Item (Join-Path $PSScriptRoot 'assets\*.png') (Join-Path $pkg 'assets')
Copy-Item (Join-Path $built 'lightcraft.exe'), (Join-Path $built 'lightcraft-agent.exe') (Join-Path $pkg 'bin')
Get-ChildItem $root -File | Where-Object { $_.Name -match '^(LICENSE|NOTICE|ATTRIBUTION\.md|THIRD)' } | Copy-Item -Destination (Join-Path $pkg 'licenses')
Copy-Item (Join-Path $root 'assets\ATTRIBUTION.md') (Join-Path $pkg 'licenses')

$clatch = Get-Command clatch -ErrorAction SilentlyContinue
$clatch = if ($clatch) { $clatch.Source } else { Join-Path $env:LOCALAPPDATA 'Clatch\bin\clatch.exe' }
$out = Join-Path $PSScriptRoot 'out'
[void](New-Item -ItemType Directory -Force $out)
if (Test-Path $clatch) {
    & $clatch validate $pkg
    if ($LASTEXITCODE -ne 0) { throw 'the package does not meet the contract' }
    Push-Location $out
    try { & $clatch pack $pkg } finally { Pop-Location }
    if ($LASTEXITCODE -ne 0) { throw 'packing failed' }
} else {
    # No Clatch on this machine (a CI runner): check the files the manifest names, then zip the package, which is all a .clapp is.
    Write-Warning 'clatch not found: checked the manifest files only and zipped the package'
    $m = Get-Content (Join-Path $pkg 'clatch.json') -Raw | ConvertFrom-Json
    foreach ($rel in @($m.launch.windows, ($m.connector.cliBin + '.exe'), $m.icon, $m.banner)) {
        if (-not (Test-Path (Join-Path $pkg $rel))) { throw "the manifest names $rel, which the package does not have" }
    }
    $zip = Join-Path $out "$($m.id)-windows-x64.zip"
    Remove-Item $zip -ErrorAction SilentlyContinue
    Compress-Archive -Path (Join-Path $pkg '*') -DestinationPath $zip
    Move-Item $zip ($zip -replace '\.zip$', '.clapp') -Force
}
Get-ChildItem $out -File | Select-Object Name, Length
