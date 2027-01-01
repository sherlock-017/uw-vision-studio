#requires -Version 7.0
[CmdletBinding()]
param(
    [string]$Executable = 'dist/UW-Vision-Studio/UW-Vision-Studio.exe',
    [switch]$SkipRender,
    [string]$Output = 'out/tour'
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
$previousHome = $env:UW_VISION_HOME
$previousMedia = $env:UW_VISION_EXAMPLES
Push-Location -LiteralPath $root
try {
    if (!$SkipRender) {
        $env:UW_VISION_HOME = Join-Path $root 'out/uw-tour-workspace'
        $env:UW_VISION_EXAMPLES = Join-Path $root 'dist/UW-Vision-Studio/examples/videos'
        if (!(Test-Path -LiteralPath (Join-Path $env:UW_VISION_EXAMPLES 'take/recording.uwrec'))) {
            throw 'Missing example recording. Run scripts/package.ps1 first.'
        }
        $p = Start-Process -WindowStyle Hidden -FilePath $Executable -WorkingDirectory $root -ArgumentList "--tour --encode-tour --with-take --quality 1 --out ""$Output""" -PassThru -Wait
        if ($p.ExitCode -ne 0) { throw "Recording failed. See $env:UW_VISION_HOME" }
    }
    $src = Join-Path $Output 'screen.mp4'
    $srt = Join-Path $Output 'tour.srt'
    $dest = Join-Path $Output 'UW-Vision-Studio.mp4'
    # The solver runs off the UI thread. Derive chapter times from the actual
    # recording. A faster or slower worker should never desync the chapter rail.
    $cues=@()
    foreach ($part in ((Get-Content -LiteralPath $srt -Raw -Encoding utf8).Trim() -split '\r?\n\r?\n')){
        $lines=$part -split '\r?\n'
        if ($lines.Count -ne 3 -or [int]($lines[0]) -ne ($cues.Count+1)){throw 'Unexpected caption numbering'}
        $time=($lines[1] -split ' --> ')[0].Replace(',','.')
        $cues+=,([TimeSpan]::Parse($time,[cultureinfo]::InvariantCulture).TotalSeconds,$lines[2])
    }
    if($cues.Count -ne 33){throw 'Update the guide chapter map to reflect changes in tour captions.'}
    $captions = ConvertTo-Json -InputObject $cues -Compress -Depth 4 -EscapeHandling EscapeHtml
    $html=Get-Content -LiteralPath 'docs/guide/template.html' -Encoding utf8 -Raw
    $marker='/* TOUR_CUES */[]'
    if (!$html.Contains($marker)){throw 'Missing cue marker'}
    $html=$html.Replace($marker,$captions)
    foreach($figure in [regex]::Matches($html,'image:"([a-z0-9-]+\.png)"')){
        $image=$figure.Groups[1].Value
        $data=[Convert]::ToBase64String([IO.File]::ReadAllBytes((Join-Path $root "docs/guide/$image")))
        $html=$html.Replace('image:"'+$image+'"','image:"data:image/png;base64,'+$data+'"')
    }
    ffmpeg -hide_banner -loglevel error -nostdin -y -i $src -i $srt -map 0:v -map 1:s -c:v copy -c:s mov_text -disposition:s:0 default -metadata:s:s:0 language=zho -movflags +faststart $dest
    if($LASTEXITCODE -ne 0){throw 'Tour mux failed.'}
    $summary=ffprobe -v error -show_entries stream=codec_name,nb_frames,duration,width,height -of json $dest | ConvertFrom-Json
    $v,$s=$summary.streams
    if ($v.codec_name -ne 'h264' -or $s.codec_name -ne 'mov_text' -or $v.width -ne 1440 -or $v.height -ne 900 -or [double]$v.duration -le $cues[-1][0]){throw 'Incomplete walkthrough.'}
    $html|Set-Content -LiteralPath (Join-Path $Output 'guide.html') -Encoding utf8NoBOM -NoNewline
    $summary.streams | Format-Table
} finally {
    $env:UW_VISION_HOME = $previousHome
    $env:UW_VISION_EXAMPLES = $previousMedia
    Pop-Location
}
