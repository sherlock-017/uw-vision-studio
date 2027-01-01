#requires -Version 7.0
# Measure the installed presets on one Windows PC. The GUI has the same test.
[CmdletBinding()]
param(
    [ValidateRange(2,600)][int]$Seconds=48,
    [string]$Executable=(Join-Path $PSScriptRoot '../dist/UW-Vision-Studio/UW-Vision-Studio.exe'),
    [string]$Results=(Join-Path $PSScriptRoot '../out/performance'),
    [ValidateSet(0,1,2,3)][int[]]$Qualities=@(0,1,2,3),
    [string]$Project=(Join-Path $PSScriptRoot '../assets/initial.uwv'),
    [ValidateSet(1,2)][int[]]$Plans=@(1,2)
)
$ErrorActionPreference='Stop'
$exe=(Resolve-Path -LiteralPath $Executable).Path
$folder=New-Item -Path $Results -ItemType Directory -Force
$fileOption=''
if ($Project) {
    $projectPath=(Resolve-Path -LiteralPath $Project).Path
    $fileOption=' --project "'+$projectPath+'"'
}
$prev=$env:UW_VISION_HOME
$env:UW_VISION_HOME=Join-Path $folder.FullName 'temporary'
$records=@()
$allCases=@()
try {
    foreach($plan in $Plans) {
        foreach($q in $Qualities) {
            $name="plan-$plan-quality-$q"
            Write-Host "Measuring $name for $Seconds seconds"
            $opts="--window-test --meter --plan $plan --quality $q --seconds $Seconds --out $name$fileOption"
            $p=Start-Process -FilePath $exe -ArgumentList $opts -WorkingDirectory $folder.FullName -PassThru -WindowStyle Hidden
            $readings=@()
            while(-not $p.WaitForExit(850)) {
                $target=$p.Id
                $rows=@(Get-CimInstance -ClassName Win32_PerfFormattedData_GPUPerformanceCounters_GPUProcessMemory -Filter "Name LIKE 'pid_${target}_%'" -ErrorAction SilentlyContinue | Where-Object {$_.Name.StartsWith("pid_${target}_")})
                if($rows.Count -gt 0){
                    $readings+=[pscustomobject]@{
                        dedicated_MiB=[Math]::Round(($rows|Measure-Object -Property DedicatedUsage -Sum).Sum/1MB,2)
                        shared_MiB=[Math]::Round(($rows|Measure-Object -Property SharedUsage -Sum).Sum/1MB,2)
                    }
                }
            }
            if ($p.ExitCode -ne 0){throw "Profile failed ($($p.ExitCode)). See $env:UW_VISION_HOME."}
            $caseDir=Join-Path $folder.FullName $name
            $summary=Get-Content -LiteralPath (Join-Path $caseDir 'profile.json') -Raw | ConvertFrom-Json
            $r=$summary.results[0]
            $allCases+=$r
            $limit=1500.0/$r.target_fps
            $late=@($r.gaps_ms|Where-Object {$_ -gt $limit}).Count
            $readings|Export-Csv -LiteralPath (Join-Path $caseDir 'memory.csv') -Encoding utf8 -NoTypeInformation
            $records+=[pscustomobject]@{
                case_name=$name
                project=$r.project
                plan=$r.plan
                target_fps=$r.target_fps
                board=$r.board
                channels=$r.channels
                resolution=($r.resolution -join 'x')
                seconds=[Math]::Round($r.seconds,2)
                fps=[Math]::Round($r.fps,2)
                median_ms=[Math]::Round($r.median_ms,2)
                p95_ms=[Math]::Round($r.p95_ms,2)
                max_ms=[Math]::Round(($r.gaps_ms|Measure-Object -Maximum).Maximum,2)
                intervals=$r.gaps_ms.Count
                gaps_over_1_5_periods=$late
                memory_samples=$readings.Count
                peak_dedicated_MiB=($readings|Measure-Object -Property dedicated_MiB -Maximum).Maximum
                peak_shared_MiB=($readings|Measure-Object -Property shared_MiB -Maximum).Maximum
            }
            $records | Export-Csv -LiteralPath (Join-Path $folder.FullName 'comparison.csv') -Encoding utf8 -NoTypeInformation
            [ordered]@{method=$summary.method;simulation=$summary.simulation;results=$allCases} | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $folder.FullName 'performance.json') -Encoding utf8
            $records[-1] | Format-List
        }
    }
} finally {
    $env:UW_VISION_HOME=$prev
}
