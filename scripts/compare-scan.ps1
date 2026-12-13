param(
    [string]$Root = '.',
    [ValidateRange(1,100)][int]$Runs = 9,
    [int[]]$Threads = @(0, 4, 8, 12)
)
# 0 means Rayon's automatic choice. Run once per setting before timing.
$ErrorActionPreference = 'Stop'
$cli = Join-Path $PSScriptRoot '..\target\release\shredr-cli.exe'
$path = (Resolve-Path -LiteralPath $Root).Path
if (!(Test-Path -LiteralPath $cli)) { throw 'Run cargo build --release --locked -p shredr-cli first.' }
if (!$Threads.Count -or ($Threads | Where-Object { $_ -lt 0 })) { throw 'Expected nonnegative thread counts.' }
$original = $env:RAYON_NUM_THREADS
$baseline = $null
try {
    $samples = foreach ($round in 0..$Runs) {
        for ($j = 0; $j -lt $Threads.Count; $j++) {
            $n = $Threads[($round + $j) % $Threads.Count]
            $env:RAYON_NUM_THREADS = if ($n) { "$n" } else { $null }
            $json = & $cli scan $path --format json
            if ($LASTEXITCODE) { throw "Scan failed for $path" }
            $report = ($json -join "`n") | ConvertFrom-Json
            $ms = $report.durationMs
            if ($report.status -ne 'complete') { throw "Incomplete scan: $($report.status). Inspect CLI warnings." }
            $snapshot = $report | Select-Object -Property * -ExcludeProperty scanId,durationMs,filesPerSecond | ConvertTo-Json -Depth 20 -Compress
            if ($null -eq $baseline) { $baseline = $snapshot }
            if ($baseline -cne $snapshot) { throw 'Report changed. Retry on a stable directory.' }
            if ($round) { [pscustomobject]@{ Threads = $n; Ms = $ms } }
        }
    }
    $samples | Group-Object Threads | ForEach-Object {
        $times = @($_.Group.Ms | Sort-Object)
        $mid = ($times.Count - 1) / 2
        [pscustomobject]@{
            Threads = $_.Name
            Runs = $times.Count
            Files = $report.filesScanned
            Dirs = $report.directoriesScanned
            MedianMs = [math]::Round(($times[[math]::Floor($mid)] + $times[[math]::Ceiling($mid)]) / 2, 2)
            MaxMs = [math]::Round($times[-1], 2)
        }
    }
} finally {
    $env:RAYON_NUM_THREADS = $original
}
