# Run on an unlocked Windows test desktop. The capture test briefly takes the mouse.
[CmdletBinding()]
param([switch]$SkipGpu)

$ErrorActionPreference = 'Stop'
if ([Environment]::OSVersion.Platform -ne 'Win32NT' -or -not [Environment]::UserInteractive) {
    throw 'Run this check from an interactive Windows desktop.'
}

function Build-TestPrograms([string[]]$CargoArgs) {
    $programs = @{}
    cargo test --locked --no-run --message-format=json-render-diagnostics @CargoArgs |
        ForEach-Object {
            $record = ConvertFrom-Json -InputObject $_
            if ($record.reason -eq 'compiler-artifact' -and $record.profile.test -and $record.executable) {
                $programs[$record.target.name] = $record.executable
            }
        }
    if ($LASTEXITCODE -ne 0) { throw "cargo test failed for $CargoArgs" }
    return $programs
}

function Invoke-DesktopCheck($Name, $Program, $Arguments, $Expected, $Settings) {
    Write-Host "Running $Name"
    if (-not $Program) { throw "Cargo did not build $Name" }
    $info = [System.Diagnostics.ProcessStartInfo]::new($Program, $Arguments)
    $info.UseShellExecute = $false
    $info.RedirectStandardOutput = $true
    foreach ($key in 'RXUI_GPU', 'RXUI_TEST_SWITCH', 'RXUI_TEST_NATIVE_WINDOW') {
        $info.EnvironmentVariables.Remove($key)
    }
    foreach ($key in $Settings.Keys) { $info.EnvironmentVariables[$key] = $Settings[$key] }
    $process = [System.Diagnostics.Process]::Start($info)
    try {
        $output = $process.StandardOutput.ReadToEndAsync()
        if (-not $process.WaitForExit(60000)) {
            $process.Kill()
            $process.WaitForExit()
            throw "$Name timed out"
        }
        $text = $output.GetAwaiter().GetResult()
        Write-Host $text
        if ($process.ExitCode -ne 0 -or -not $text.Contains($Expected)) {
            throw "$Name failed or did not run (exit $($process.ExitCode))"
        }
    } finally {
        $process.Dispose()
    }
}

Push-Location (Join-Path $PSScriptRoot '../../..')
try {
    $drag = Build-TestPrograms @('-p', 'draglet', '--lib', '--no-default-features', '--features', 'win32')
    $app = Build-TestPrograms @('-p', 'rxui', '--features', 'wgpu', '--test', 'wakes', '--test', 'switching')
    $cli = Build-TestPrograms @('-p', 'rxui-cli', '--test', 'project')
    Invoke-DesktopCheck 'Windows ZIP' $cli.project `
        '--exact archives_require_a_lock_and_contain_only_the_native_bundle' '1 passed' @{}
    Invoke-DesktopCheck 'Win32 mouse capture' $drag.draglet `
        '--ignored --exact windows::tests::native_winit_release_theft_and_destruction' '1 passed' @{}
    Invoke-DesktopCheck 'Window wakes and CPU time' $app.wakes '' 'with changes' @{ RXUI_TEST_NATIVE_WINDOW = '1' }
    Invoke-DesktopCheck 'Missing GPU' $app.switching '' 'ok, frames per window' @{
        RXUI_TEST_SWITCH = 'cpu'
        RXUI_GPU = 'rxui-no-such-adapter'
    }
    if ($SkipGpu) {
        Write-Warning 'Skipped Direct3D 12'
    } else {
        Invoke-DesktopCheck 'Direct3D 12 round trips' $app.switching '' 'ok, frames per window' @{ RXUI_TEST_SWITCH = 'gpu' }
    }
} finally {
    Pop-Location
}
