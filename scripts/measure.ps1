param(
    [string[]]$Roots = @("."),
    [ValidateRange(1,100)][int]$Runs = 5
)
$ErrorActionPreference = 'Stop'
$cli = Join-Path $PSScriptRoot '..\target\debug\shredr-cli.exe'
foreach ($root in $Roots) {
    $path = (Resolve-Path -LiteralPath $root).Path
    foreach ($iteration in 1..$Runs) {
        $json = & $cli scan $path --format json
        if ($LASTEXITCODE -ne 0) { throw "Scan failed for $path" }
        $report = $json | ConvertFrom-Json
        [pscustomobject]@{
            Root = $path
            Run = $iteration
            Status = $report.status
            Files = $report.filesScanned
            Directories = $report.directoriesScanned
            Milliseconds = [math]::Round($report.durationMs, 1)
            FilesPerSecond = [math]::Round($report.filesPerSecond)
        }
    }
}
