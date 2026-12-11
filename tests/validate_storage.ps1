param([switch]$PolicyOnly)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot '../tools/build_storage.ps1')

function Assert-Equal($actual, $expected, $message) {
    if ($actual -cne $expected) { throw "$message (actual: $actual; expected: $expected)" }
}
function Assert-Throws([scriptblock]$action, $pattern) {
    try { & $action } catch {
        if ($_.Exception.Message -notmatch $pattern) { throw }
        return
    }
    throw "Expected rejection matching $pattern"
}

# Compile-only checks must stay usable even when linking is blocked.
$empty = Get-TwCargoBuildPlan @() 'target'
Assert-Equal $empty.Links $false 'Storage-only invocation does not link'
$full = Get-TwCargoBuildPlan @('test', 'one_test_name') 'target'
Assert-Equal $full.FullSuite $true 'A name filter still selects all test targets'
Assert-Throws { Assert-TwDevelopmentCheck $full } 'batch'
Assert-TwDevelopmentCheck $full -BuildCheckpoint

# Development tests may compile only one explicitly selected Cargo target.
foreach ($arguments in @(
    @('test', '--offline', '--lib', 'asset::resources::'),
    @('test', '--lib', 'resource_replacement_cancel', '--', '--test-threads=1'),
    @('test', '--test', 'asset_agent', 'resource_commands::'),
    @('test', '--test=asset_document')
)) {
    $focusedPlan = Get-TwCargoBuildPlan $arguments 'target'
    Assert-TwDevelopmentCheck $focusedPlan -FocusedTests
}
foreach ($arguments in @(
    @('test'), @('test', 'resource'), @('test', '--lib'),
    @('test', '--lib', '--', '--nocapture'),
    @('test', '--tests'), @('test', '--all-targets'),
    @('test', '--lib', '--test', 'asset_agent', 'resource'),
    @('test', '--test', '*'), @('test', '--test=asset_*'),
    @('test', '--test', 'asset_agent', '--test', 'asset_document'),
    @('test', '--lib', 'resource', '--workspace'),
    @('test', '--test', 'asset_agent', '--release'),
    @('test', '--test', 'asset_agent', '--target-dir', 'other-cache'),
    @('test', '--doc'), @('test', '--bin', 'texture-workshop'),
    @('build', '--bin', 'texture-workshop'), @('check', '--lib')
)) {
    $focusedPlan = Get-TwCargoBuildPlan $arguments 'target'
    Assert-Throws { Assert-TwDevelopmentCheck $focusedPlan -FocusedTests } 'FocusedTests'
}
$focusedPlan = Get-TwCargoBuildPlan @('test', '--lib', 'resources::') 'target'
Assert-Throws { Assert-TwDevelopmentCheck $focusedPlan -FocusedTests -BuildCheckpoint } 'Choose'
foreach ($arguments in @(@('check', '--tests', '--examples'), @('clippy', '--all-targets'), @('fmt', '--all', '--', '--check'))) {
    $plan = Get-TwCargoBuildPlan $arguments 'target'
    Assert-Equal $plan.Links $false 'Compile-only and formatting checks do not link project executables'
    Assert-TwDevelopmentCheck $plan
    Assert-TwBuildCapacity $plan ([pscustomobject]@{Bytes=30GB; FreeBytes=1GB}) -WarningAction SilentlyContinue
}
foreach ($arguments in @(@('test', '--lib', 'settings::'), @('test', '--test=cli'), @('test', '--doc'))) {
    $plan = Get-TwCargoBuildPlan $arguments 'target'
    Assert-Equal $plan.Links $true 'Runtime tests need compiled code'
    Assert-Equal $plan.FullSuite $false 'Explicit target selection is focused'
}
$plan = Get-TwCargoBuildPlan @('check', '--target-dir', 'other-cache') 'target'
Assert-Equal $plan.TargetDirectory ([IO.Path]::GetFullPath('other-cache')) 'Separate target-dir option is honored'
$plan = Get-TwCargoBuildPlan @('check', '--target-dir=another-cache') 'target'
Assert-Equal $plan.TargetDirectory ([IO.Path]::GetFullPath('another-cache')) 'Joined target-dir option is honored'
Assert-Throws { Assert-TwBuildCapacity $full ([pscustomobject]@{Bytes=20GB; FreeBytes=100GB}) -WarningAction SilentlyContinue } '20 GiB'
Assert-Throws { Assert-TwBuildCapacity $full ([pscustomobject]@{Bytes=1GB; FreeBytes=49GB}) } '50 GiB'
Assert-TwBuildCapacity $full ([pscustomobject]@{Bytes=1GB; FreeBytes=50GB})
Assert-TwBuildCapacity $full ([pscustomobject]@{Bytes=1GB; FreeBytes=1GB}) -AfterBuild
$warnings = @()
Assert-TwBuildCapacity $full ([pscustomobject]@{Bytes=15GB; FreeBytes=100GB}) -WarningVariable warnings -WarningAction SilentlyContinue
Assert-Equal $warnings.Count 1 'Warn at 15 GiB before the hard limit'

# Exercise actual size accounting and safe cleanup with a tiny owned fixture.
if ($PolicyOnly) {
    Write-Output 'PASS: focused-test selection, build classification and capacity policies'
    return
}
$fixture = Join-Path ([IO.Path]::GetTempPath()) ('tw-build-storage-' + [guid]::NewGuid().ToString('N'))
try {
    foreach ($name in @('debug', 'diagnostic', 'release', 'other-target/debug')) {
        $directory = Join-Path $fixture "target/$name"
        New-Item -ItemType Directory -Path $directory -Force | Out-Null
        [IO.File]::WriteAllBytes((Join-Path $directory 'fixture.bin'), [byte[]]::new(64))
    }
    $hidden = Join-Path $fixture 'target/debug/.hidden.bin'
    [IO.File]::WriteAllBytes($hidden, [byte[]]::new(16))
    if ($IsWindows) { [IO.File]::SetAttributes($hidden, [IO.FileAttributes]::Hidden) }
    $usage = Get-TwBuildStorage (Join-Path $fixture 'target')
    Assert-Equal $usage.Bytes 208 'Debug accounting includes hidden, diagnostic and cross-target caches, excludes release'
    New-Item -ItemType Directory -Path (Join-Path $fixture 'tests'), (Join-Path $fixture 'target/debug/deps') | Out-Null
    [IO.File]::WriteAllText((Join-Path $fixture 'tests/prunable.rs'), '// fixture')
    $known = Join-Path $fixture 'target/debug/deps/prunable-0123456789abcdef.exe'
    $unknown = Join-Path $fixture 'target/debug/deps/other-0123456789abcdef.exe'
    [IO.File]::WriteAllBytes($known, [byte[]]::new(64))
    [IO.File]::WriteAllBytes($unknown, [byte[]]::new(32))
    Clear-TwIntegrationTestBinaries $fixture -WhatIf | Out-Null
    Assert-Equal (Test-Path -LiteralPath $known) $true 'Prune dry run preserves test executables'
    $pruned = Clear-TwIntegrationTestBinaries $fixture
    Assert-Equal $pruned.RemovedFiles 1 'Prune removes only the declared test executable'
    Assert-Equal (Test-Path -LiteralPath $unknown) $true 'Prune preserves unknown files and application binaries'
    Assert-Equal (Test-Path -LiteralPath (Join-Path $fixture 'tests/prunable.rs')) $true 'Prune preserves source'
    Clear-TwDebugBuilds $fixture -WhatIf | Out-Null
    Assert-Equal (Test-Path -LiteralPath (Join-Path $fixture 'target/debug/fixture.bin')) $true 'Dry run preserves debug artifacts'
    Clear-TwDebugBuilds $fixture | Out-Null
    Assert-Equal (Test-Path -LiteralPath (Join-Path $fixture 'target/debug')) $false 'Cleanup removes the owned debug directory'
    Assert-Equal (Test-Path -LiteralPath (Join-Path $fixture 'target/release/fixture.bin')) $true 'Cleanup preserves release artifacts'
    Assert-Equal (Test-Path -LiteralPath (Join-Path $fixture 'target/other-target/debug/fixture.bin')) $true 'Cleanup does not guess at other directories'
    if ($IsWindows) {
        $outside = Join-Path $fixture 'preserved'
        New-Item -ItemType Directory -Path $outside | Out-Null
        [IO.File]::WriteAllText((Join-Path $outside 'keep.txt'), 'keep')
        $link = Join-Path $fixture 'target/debug'
        New-Item -ItemType Junction -Path $link -Target $outside | Out-Null
        try {
            Assert-Throws { Clear-TwDebugBuilds $fixture } 'owned debug profile directory'
            New-Item -ItemType Directory -Path (Join-Path $outside 'deps') | Out-Null
            $linkedTest = Join-Path $outside 'deps/prunable-0123456789abcdef.exe'
            [IO.File]::WriteAllBytes($linkedTest, [byte[]]::new(16))
            Assert-Throws { Clear-TwIntegrationTestBinaries $fixture } 'reparse point'
            Assert-Equal ((Get-Item -LiteralPath $linkedTest).Length) 16 'Prune preserves a junction target'
            Assert-Equal ([IO.File]::ReadAllText((Join-Path $outside 'keep.txt'))) 'keep' 'Cleanup preserves a junction target'
        } finally { Remove-Item -LiteralPath $link -Force }
    }
} finally {
    if (Test-Path -LiteralPath $fixture) { Remove-Item -LiteralPath $fixture -Recurse -Force }
}
Write-Output 'PASS: build storage classification, budgets, accounting and cleanup'
