param(
    [Parameter(Mandatory=$true)][string]$Recording,
    [Parameter(Mandatory=$true)][string]$Output
)
$ErrorActionPreference='Stop'
$info=Get-Content -Raw -LiteralPath (Join-Path $Recording 'recording.uwrec')|ConvertFrom-Json
if ($info.source -ne '仿真'){throw 'Only generate bundled examples from simulation.'}
$tool=if($env:UW_VISION_FFMPEG){$env:UW_VISION_FFMPEG}else{'ffmpeg'}
New-Item -ItemType Directory -Path $Output -Force|Out-Null
for($i=0;$i -lt $info.slots.Count;$i++){
    $id=$info.slots[$i]
    if ($id -notmatch '^[CM]\d{2}$'){throw 'Unexpected slot ID.'}
    $frames=Join-Path $Recording ('sensor-{0:00}' -f ($i+1))
    & $tool -nostdin -y -hide_banner -loglevel error -framerate $info.fps -i (Join-Path $frames "%08d.png") -an -c:v libx264 -preset fast -pix_fmt yuv420p -crf 19 -threads 2 -movflags +faststart (Join-Path $Output "$id.mp4")
    if($LASTEXITCODE -ne 0){throw "$id failed"}
    & $tool -nostdin -y -hide_banner -loglevel error -i (Join-Path $frames "00000000.png") -frames:v 1 -vf alphaextract -update 1 (Join-Path $Output "$id-mask.png")
    if($LASTEXITCODE -ne 0){throw "$id mask failed"}
}
Copy-Item -LiteralPath (Join-Path $Recording 'project.uwv') -Destination (Join-Path $Output 'project.uwv') -Force
Get-ChildItem -LiteralPath $Output -File | Measure-Object -Sum Length
