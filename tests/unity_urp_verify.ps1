param(
    [Parameter(Mandatory=$true)][string]$Output,
    [string]$Unity = 'D:/Unity/6000.3.26f1/Editor/Unity.exe',
    [string]$Game = 'D:/UnityVCS/ProjectWonder/Wright Of Wonder',
    [switch]$SkipEditor
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root
$outputPath = [IO.Path]::GetFullPath((Join-Path $root $Output))
$allowed = [IO.Path]::GetFullPath((Join-Path $root 'outputs')) + [IO.Path]::DirectorySeparatorChar
if (!$outputPath.StartsWith($allowed, [StringComparison]::OrdinalIgnoreCase)) {
    throw 'Evidence must be inside workspace outputs.'
}
& .tools/venv/Scripts/python.exe -X utf8 tests/unity_urp_setup.py $outputPath
if ($LASTEXITCODE -ne 0) { throw 'Project setup failed.' }
$data = Join-Path (Split-Path $Unity) 'Data'
$mono = Join-Path $data 'MonoBleedingEdge/bin/mono.exe'
$compiler = Join-Path $data 'MonoBleedingEdge/lib/mono/4.5/csc.exe'
$contract = Join-Path $outputPath 'contract'
New-Item -ItemType Directory -Path $contract | Out-Null
Copy-Item outputs/laundromat-texturing-20261114-01/washer-export/texture-workshop.json (Join-Path $contract 'fixture.json')
& $mono $compiler -nologo -nowarn:0649 -r:System.Web.Extensions.dll "-out:$contract/contract.exe" tests/UnityImporterContract.cs integrations/unity/Editor/TextureWorkshopImporter.cs
if ($LASTEXITCODE -ne 0) { throw 'Contract runner compilation failed.' }
& $mono "$contract/contract.exe" $contract | Tee-Object "$contract/results.txt"
if ($LASTEXITCODE -ne 0) { throw 'Contract tests failed.' }
$references = @('-nologo', '-noconfig', '-nowarn:0649', '-target:library', '-nostdlib', "-r:$data/NetStandard/ref/2.1.0/netstandard.dll", "-r:$data/Managed/UnityEditor.dll")
$references += Get-ChildItem "$data/Managed/UnityEngine" -Filter '*.dll' | ForEach-Object { '-r:' + $_.FullName }
& $mono $compiler $references "-out:$outputPath/TextureWorkshopImporter.dll" integrations/unity/Editor/TextureWorkshopImporter.cs 2>&1 | Tee-Object "$outputPath/compile.txt"
if ($LASTEXITCODE -ne 0) { throw 'Importer compilation against Unity failed.' }
& $mono $compiler $references "-out:$outputPath/UnityUrpValidation.dll" "-r:$outputPath/TextureWorkshopImporter.dll" "-r:$Game/Library/ScriptAssemblies/Unity.RenderPipelines.Universal.Runtime.dll" "-r:$Game/Library/ScriptAssemblies/Unity.RenderPipelines.Core.Runtime.dll" tests/UnityUrpValidation.cs 2>&1 | Tee-Object "$outputPath/harness-compile.txt"
if ($LASTEXITCODE -ne 0) { throw 'Unity harness compilation failed.' }
if ($SkipEditor) {
    Write-Output "Contract checks and Unity API compilation completed. Editor execution explicitly skipped: $outputPath"
    exit 0
}
$projectPath = Join-Path $outputPath 'project'
$logPath = Join-Path $outputPath 'unity.log'
$process = Start-Process -FilePath $Unity -ArgumentList @('-batchmode', '-projectPath', $projectPath, '-executeMethod', 'UnityUrpValidation.Run', '-logFile', $logPath) -WindowStyle Hidden -PassThru
$process.Id | Set-Content "$outputPath/unity.pid"
$stopAt = [DateTime]::UtcNow.AddMinutes(5)
while (!$process.HasExited -and [DateTime]::UtcNow -lt $stopAt) {
    Start-Sleep -Milliseconds 500
    $process.Refresh()
}
if (!$process.HasExited) {
    Stop-Process -Id $process.Id
    throw 'Unity validation timed out; inspect unity.log.'
}
$process.ExitCode | Set-Content "$outputPath/unity-exit.txt"
Write-Output "Unity exit: $($process.ExitCode). Evidence: $outputPath"
exit $process.ExitCode
