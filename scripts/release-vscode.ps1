param(
    [switch]$SkipCargoBuild,
    [switch]$SkipNpmInstall
)

$ErrorActionPreference = "Stop"

$repoRoot = Split-Path -Parent $PSScriptRoot
$extensionRoot = Join-Path $repoRoot "editors\vscode"
$serverBinary = Join-Path $repoRoot "target\debug\vba_lsp.exe"

Write-Host "Repository root: $repoRoot"
Write-Host "Extension root:  $extensionRoot"

if (-not (Test-Path $extensionRoot)) {
    throw "VS Code extension folder not found: $extensionRoot"
}

if (-not $SkipCargoBuild) {
    Write-Host "Building Rust language server..."
    Push-Location $repoRoot
    try {
        cargo build --bin vba_lsp
    }
    finally {
        Pop-Location
    }
}

if (-not (Test-Path $serverBinary)) {
    throw "Expected language server binary not found: $serverBinary"
}

$env:npm_config_cache = Join-Path $extensionRoot ".npm-cache"
$env:npm_config_prefix = Join-Path $extensionRoot ".npm-global"

Push-Location $extensionRoot
try {
    if (-not $SkipNpmInstall) {
        Write-Host "Installing or refreshing extension dependencies..."
        npm install
    }

    $vsceCmd = Join-Path $extensionRoot "node_modules\.bin\vsce.cmd"
    if (-not (Test-Path $vsceCmd)) {
        throw "vsce executable not found. Run npm install in $extensionRoot first."
    }

    Write-Host "Bundling extension..."
    npm run build

    Write-Host "Packaging VSIX..."
    & $vsceCmd package

    $vsix = Join-Path $extensionRoot "vb6-vba-lsp-0.1.0.vsix"
    if (-not (Test-Path $vsix)) {
        throw "Expected VSIX was not created: $vsix"
    }

    Write-Host ""
    Write-Host "Done."
    Write-Host "Server binary: $serverBinary"
    Write-Host "VSIX package:  $vsix"
}
finally {
    Pop-Location
}
