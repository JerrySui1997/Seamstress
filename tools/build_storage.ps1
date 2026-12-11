# Shared by validate.ps1 and its lightweight PowerShell regression checks.
function Get-TwCargoBuildPlan {
    param([string[]]$Arguments, [string]$DefaultTargetDirectory)
    $Arguments = @($Arguments | Where-Object { $_ })
    $separator = [Array]::IndexOf($Arguments, '--')
    if ($separator -ge 0) { $Arguments = @($Arguments | Select-Object -First $separator) }
    $directory = $DefaultTargetDirectory
    for ($i = 0; $i -lt $Arguments.Count; $i++) {
        if ($Arguments[$i] -eq '--target-dir') {
            if (++$i -ge $Arguments.Count) { throw '--target-dir requires a directory' }
            $directory = $Arguments[$i]
        } elseif ($Arguments[$i].StartsWith('--target-dir=')) {
            $directory = $Arguments[$i].Substring(13)
        }
    }
    $command = @($Arguments | Where-Object { $_ -match '^(check|clippy|fmt|test|build|run|rustc|bench)$' } | Select-Object -First 1)
    $focused = @($Arguments | Where-Object { $_ -match '^--(lib|bin|test|example|bench|doc)(=|$)' }).Count -gt 0
    $allTargets = @($Arguments | Where-Object { $_ -match '^--(all-targets|tests|bins|examples|benches)$' }).Count -gt 0
    [pscustomobject]@{
        Arguments = $Arguments
        TargetDirectory = [IO.Path]::GetFullPath($directory, [IO.Path]::GetDirectoryName([IO.Path]::GetFullPath($DefaultTargetDirectory)))
        Links = $command.Count -gt 0 -and $command[0] -in @('test', 'build', 'run', 'rustc', 'bench')
        IsTest = $command.Count -gt 0 -and $command[0] -eq 'test'
        FullSuite = $command.Count -gt 0 -and $command[0] -eq 'test' -and (!$focused -or $allTargets)
    }
}

function Get-TwBuildStorage {
    param([string]$TargetDirectory)
    $directories = @()
    if (Test-Path -LiteralPath $TargetDirectory) {
        $roots = @((Get-Item -LiteralPath $TargetDirectory)) + @(Get-ChildItem -LiteralPath $TargetDirectory -Directory -Force)
        foreach ($root in $roots) {
            if ($root.Attributes -band [IO.FileAttributes]::ReparsePoint) { continue }
            foreach ($profile in @('debug', 'diagnostic')) {
                $candidate = Join-Path $root.FullName $profile
                if (Test-Path -LiteralPath $candidate -PathType Container) { $directories += $candidate }
            }
        }
    }
    $bytes = 0L
    foreach ($directory in $directories) {
        $bytes += [long](Get-ChildItem -LiteralPath $directory -File -Recurse -Force -ErrorAction Stop | Measure-Object Length -Sum).Sum
    }
    $drive = [IO.DriveInfo]::new([IO.Path]::GetPathRoot($TargetDirectory))
    [pscustomobject]@{ TargetDirectory=$TargetDirectory; Bytes=$bytes; GiB=[math]::Round($bytes / 1GB, 3); FreeBytes=$drive.AvailableFreeSpace }
}

function Assert-TwBuildCapacity {
    [CmdletBinding()]
    param($Plan, $Usage, [switch]$AfterBuild)
    if ($Usage.Bytes -ge 15GB) { Write-Warning ('Debug artifacts use {0:N2} GiB (15 GiB warning; 20 GiB link limit).' -f ($Usage.Bytes / 1GB)) }
    if ($Plan.Links -and $Usage.Bytes -ge 20GB) {
        throw 'Debug artifacts reached 20 GiB. Inspect -StorageReport, then clean inactive debug artifacts with -CleanDebug. Compilation-only checks remain available.'
    }
    if (!$AfterBuild -and $Plan.FullSuite -and $Usage.FreeBytes -lt 50GB) {
        throw 'A full test-suite build requires 50 GiB free. Use cargo check or a focused test target while reclaiming space.'
    }
}

function Assert-TwFocusedTestArguments {
    param([string[]]$Arguments)
    if (!$Arguments.Count -or $Arguments[0] -ne 'test') {
        throw '-FocusedTests requires cargo test with one explicit --lib or --test target'
    }
    $targets = @()
    $filter = $null
    for ($i = 1; $i -lt $Arguments.Count; $i++) {
        $argument = $Arguments[$i]
        if ($argument -eq '--lib') {
            $targets += 'lib'
        } elseif ($argument -eq '--test' -or $argument.StartsWith('--test=')) {
            if ($argument -eq '--test') {
                if (++$i -ge $Arguments.Count -or $Arguments[$i].StartsWith('-')) {
                    throw '-FocusedTests requires a name after --test'
                }
                $targetName = $Arguments[$i]
            } else { $targetName = $argument.Substring(7) }
            if ([string]::IsNullOrWhiteSpace($targetName) -or $targetName -match '[*?\[\]]') {
                throw '-FocusedTests requires one concrete --test name; wildcard targets need -BuildCheckpoint'
            }
            $targets += 'test'
        } elseif ($argument -in @('--offline', '--locked', '--frozen', '--quiet', '-q', '--verbose', '-v', '--no-fail-fast') -or
                  $argument -match '^--message-format=.+$') {
            continue
        } elseif ($argument.StartsWith('-')) {
            throw "-FocusedTests does not allow '$argument'; use -BuildCheckpoint for broader validation or alternate build settings"
        } elseif ($null -ne $filter) {
            throw '-FocusedTests accepts at most one module/test filter'
        } else {
            $filter = $argument
        }
    }
    if ($targets.Count -ne 1) {
        throw '-FocusedTests requires exactly one --lib or --test target; broad/multiple targets need -BuildCheckpoint'
    }
    if ($targets[0] -eq 'lib' -and [string]::IsNullOrWhiteSpace($filter)) {
        throw '-FocusedTests --lib requires a module/test filter'
    }
}

function Assert-TwDevelopmentCheck {
    param($Plan, [switch]$BuildCheckpoint, [switch]$FocusedTests)
    if ($BuildCheckpoint -and $FocusedTests) { throw 'Choose either -FocusedTests or -BuildCheckpoint' }
    if ($FocusedTests) {
        Assert-TwFocusedTestArguments $Plan.Arguments
        return
    }
    if ($Plan.Links -and !$BuildCheckpoint) {
        throw 'Executable generation requires -FocusedTests for one development test target, or -BuildCheckpoint after completing the feature batch.'
    }
}

function Clear-TwDebugBuilds {
    [CmdletBinding(SupportsShouldProcess=$true, ConfirmImpact='Medium')]
    param([string]$RepositoryRoot)
    $root = (Resolve-Path -LiteralPath $RepositoryRoot -ErrorAction Stop).Path
    $target = Join-Path $root 'target'
    if (!(Test-Path -LiteralPath $target)) { return }
    if ((Get-Item -LiteralPath $target).Attributes -band [IO.FileAttributes]::ReparsePoint) { throw 'Refusing cleanup through a target reparse point' }
    if (Get-Process cargo,rustc,rust-lld -ErrorAction SilentlyContinue) { throw 'Stop active builds before cleaning debug artifacts' }
    foreach ($profile in @('debug', 'diagnostic')) {
        $candidate = Join-Path $target $profile
        if (!(Test-Path -LiteralPath $candidate)) { continue }
        $resolved = (Resolve-Path -LiteralPath $candidate -ErrorAction Stop).Path
        if ($resolved -ne (Join-Path $root "target/$profile") -or ((Get-Item -LiteralPath $resolved).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw 'Refusing cleanup outside the owned debug profile directory'
        }
        foreach ($process in @(Get-Process -Name texture-workshop -ErrorAction SilentlyContinue)) {
            if (!$process.Path -or $process.Path.StartsWith($resolved + [IO.Path]::DirectorySeparatorChar, [StringComparison]::OrdinalIgnoreCase)) {
                throw 'Close the application using this debug profile before cleanup'
            }
        }
        if ($PSCmdlet.ShouldProcess($resolved, 'Remove regenerable build artifacts')) { Remove-Item -LiteralPath $resolved -Recurse -Force -ErrorAction Stop }
    }
}

function Clear-TwIntegrationTestBinaries {
    [CmdletBinding(SupportsShouldProcess=$true, ConfirmImpact='Medium')]
    param([string]$RepositoryRoot)
    $root = (Resolve-Path -LiteralPath $RepositoryRoot -ErrorAction Stop).Path
    $directory = Join-Path $root 'target/debug/deps'
    $count = 0
    $bytes = 0L
    if (Test-Path -LiteralPath $directory -PathType Container) {
        foreach ($relative in @('target', 'target/debug', 'target/debug/deps')) {
            $expected = Join-Path $root $relative
            $item = Get-Item -LiteralPath $expected -ErrorAction Stop
            if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint -or (Resolve-Path -LiteralPath $expected).Path -ne $expected) {
                throw 'Refusing prune through a reparse point or outside the owned debug directory'
            }
        }
        if (Get-Process cargo,rustc,rust-lld -ErrorAction SilentlyContinue) { throw 'Stop active builds before pruning test binaries' }
        foreach ($process in Get-Process) {
            try { $executable = $process.Path } catch { continue }
            if ($executable -and $executable.StartsWith($directory + [IO.Path]::DirectorySeparatorChar, [StringComparison]::OrdinalIgnoreCase)) {
                throw 'Wait for active debug tests to finish before pruning'
            }
        }
        $testNames = @(Get-ChildItem -LiteralPath (Join-Path $root 'tests') -File -Filter '*.rs' -ErrorAction Stop | ForEach-Object { $_.BaseName.Replace('-', '_') })
        foreach ($file in @(Get-ChildItem -LiteralPath $directory -File -Filter '*.exe')) {
            $artifactMatch = [regex]::Match($file.Name, '^(.+)-[0-9a-f]{16}\.exe$')
            if (!$artifactMatch.Success -or $artifactMatch.Groups[1].Value -notin $testNames -or ($file.Attributes -band [IO.FileAttributes]::ReparsePoint)) { continue }
            if ($PSCmdlet.ShouldProcess($file.FullName, 'Remove inactive integration-test executable')) {
                Remove-Item -LiteralPath $file.FullName -Force -ErrorAction Stop
                $count++
                $bytes += $file.Length
            }
        }
    }
    [pscustomobject]@{ Directory=$directory; RemovedFiles=$count; RemovedBytes=$bytes }
}
