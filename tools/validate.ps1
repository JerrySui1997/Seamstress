[CmdletBinding(PositionalBinding=$false, SupportsShouldProcess=$true)]
param(
    [string]$ToolchainRoot,
    [string]$Python,
    [switch]$StorageReport,
    [switch]$CleanDebug,
    [switch]$PruneTestBinaries,
    [switch]$BuildCheckpoint,
    [switch]$FocusedTests,
    [Parameter(ValueFromRemainingArguments=$true)][string[]]$CargoArguments
)
$ErrorActionPreference = 'Stop'
$repo = Split-Path $PSScriptRoot -Parent
. (Join-Path $PSScriptRoot 'build_storage.ps1')
$env:CARGO_TARGET_DIR = Join-Path $repo 'target'
if ($CleanDebug -and $PruneTestBinaries) { throw 'Choose either -CleanDebug or -PruneTestBinaries' }
if ($FocusedTests -and ($CleanDebug -or $PruneTestBinaries)) { throw 'Run -FocusedTests separately from cleanup' }
if ($PruneTestBinaries) {
    if ($CargoArguments.Count) { throw 'Run -PruneTestBinaries separately from Cargo commands' }
    Clear-TwIntegrationTestBinaries $repo | ConvertTo-Json
    exit 0
}
if ($CleanDebug) {
    if ($CargoArguments.Count) { throw 'Run -CleanDebug separately from Cargo commands' }
    Clear-TwDebugBuilds $repo
    exit 0
}
if (!$CargoArguments.Count) { $CargoArguments = @('check', '--offline') }
$buildPlan = Get-TwCargoBuildPlan $CargoArguments $env:CARGO_TARGET_DIR
$usage = Get-TwBuildStorage $buildPlan.TargetDirectory
if ($StorageReport) { $usage | ConvertTo-Json; exit 0 }
Assert-TwDevelopmentCheck $buildPlan -BuildCheckpoint:$BuildCheckpoint -FocusedTests:$FocusedTests
Assert-TwBuildCapacity $buildPlan $usage
if ($buildPlan.IsTest) {
    # Keep native handle-pinning tests and preference/recovery writes inside
    # disposable workspace storage, away from the real user profile.
    $scratch = Join-Path $env:CARGO_TARGET_DIR ('tmp/validation-' + [guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $scratch -Force | Out-Null
    $env:TEMP = $scratch
    $env:TMP = $scratch
    $env:APPDATA = Join-Path $scratch 'profile/roaming'
    $env:LOCALAPPDATA = Join-Path $scratch 'profile/local'
    Write-Verbose "Isolated test scratch: $scratch"
}
$env:PYTHONPATH = (Join-Path $repo '.tools/python')
if ($Python) { $env:TEXTURE_WORKSHOP_PYTHON = $Python }
if ($ToolchainRoot) {
    $env:RUSTUP_HOME = Join-Path $ToolchainRoot 'rustup'
    $env:CARGO_HOME = Join-Path $ToolchainRoot 'cargo'
    $toolchain = Join-Path $env:RUSTUP_HOME 'toolchains/stable-x86_64-pc-windows-gnu'
    $llvm = Get-ChildItem -LiteralPath (Join-Path $ToolchainRoot 'llvm') -Directory | Select-Object -First 1
    $env:PATH = (Join-Path $llvm.FullName 'bin') + ';' + (Join-Path $env:CARGO_HOME 'bin') + ';' + $env:PATH
    $env:CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER = Join-Path $toolchain 'lib/rustlib/x86_64-pc-windows-gnu/bin/rust-lld.exe'
    $env:RUSTFLAGS = '-Clink-self-contained=yes -Clinker-flavor=ld.lld'
    $cargo = Join-Path $env:CARGO_HOME 'bin/cargo.exe'
} else { $cargo = 'cargo' }
Push-Location $repo
try {
    & $cargo @CargoArguments
    $result = $LASTEXITCODE
    if ($buildPlan.Links) { Assert-TwBuildCapacity $buildPlan (Get-TwBuildStorage $buildPlan.TargetDirectory) -AfterBuild }
} finally { Pop-Location }
exit $result
