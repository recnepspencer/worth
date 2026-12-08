param(
    [Parameter(Mandatory)]
    [string] $CourtBinary
)

$ErrorActionPreference = 'Stop'
$binary = (Resolve-Path -LiteralPath $CourtBinary).Path
$court = 'projection_wire::cost::stalled_projection_ten_thousand_commit_working_set'

function Measure-CourtPeak([bool] $Control) {
    $oldControl = $env:WORTH_PROJECTION_RSS_CONTROL
    $outputFile = (New-TemporaryFile).FullName
    $errorFile = (New-TemporaryFile).FullName
    try {
        $env:WORTH_PROJECTION_RSS_CONTROL = if ($Control) { '1' } else { $null }
        $process = Start-Process -FilePath $binary -ArgumentList @('--exact', $court, '--ignored') `
            -WindowStyle Hidden -PassThru -RedirectStandardOutput $outputFile -RedirectStandardError $errorFile
        # Retain the process handle so Windows PowerShell can read ExitCode after exit.
        $null = $process.Handle
        $peak = 0L
        while (!$process.WaitForExit(100)) {
            $process.Refresh()
            if (!$process.HasExited) {
                $peak = [Math]::Max($peak, $process.PeakWorkingSet64)
            }
        }
        if ($process.ExitCode -ne 0 -or $peak -eq 0) {
            $details = Get-Content -LiteralPath $outputFile, $errorFile | Out-String
            throw "Projection court failed (control=$Control, exit=$($process.ExitCode), peak=$peak).`n$details"
        }
        return $peak
    } finally {
        $env:WORTH_PROJECTION_RSS_CONTROL = $oldControl
        Remove-Item -LiteralPath $outputFile, $errorFile
    }
}

$oldStack = $env:RUST_MIN_STACK
try {
    $env:RUST_MIN_STACK = '67108864'
    $baseline = Measure-CourtPeak $true
    Write-Host "Baseline peak: $baseline bytes."
    $stalled = Measure-CourtPeak $false
} finally {
    $env:RUST_MIN_STACK = $oldStack
}
$delta = $stalled - $baseline
Write-Output "Stalled peak: $stalled bytes. Difference: $delta bytes."
if ($delta -gt 2MB) {
    throw "The stalled projection exceeded the 2 MiB differential working-set budget."
}
