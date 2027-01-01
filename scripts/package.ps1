#requires -Version 7.0
[CmdletBinding()]
param([switch]$SkipBuild)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
$binRoot = Join-Path $root 'dist'
$bundle = Join-Path $binRoot 'UW-Vision-Studio'
$examples = Join-Path $bundle 'examples'
New-Item -ItemType Directory -Force -Path $bundle,$examples | Out-Null
$target = 'x86_64-pc-windows-msvc'
$prev = $env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS
$prevData = $env:UW_VISION_HOME
Push-Location -LiteralPath $root
try {
    if (-not $SkipBuild) {
        $env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS = '-C target-feature=+crt-static'
        cargo build --release --locked --target $target
        if ($LASTEXITCODE -ne 0) {throw 'Failed to build Windows release'}
    }
    $exe = Join-Path $bundle 'UW-Vision-Studio.exe'
    $targetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { 'target' }
    Copy-Item -LiteralPath (Join-Path $targetDir "$target/release/uw-vision-studio.exe") -Destination $exe -Force
    Copy-Item -LiteralPath 'docs/user-guide.md' -Destination (Join-Path $bundle '使用指南.md') -Force
    Copy-Item -LiteralPath 'docs/quick-start.txt' -Destination (Join-Path $bundle '快速开始.txt') -Force
    Copy-Item -LiteralPath 'docs/release-notes.md' -Destination (Join-Path $bundle '更新记录.md') -Force
    Copy-Item -LiteralPath 'assets/rays-synthetic-640x360.csv' -Destination $examples -Force
    $env:UW_VISION_HOME = Join-Path $root 'out/uw-packaging'
    $p = Start-Process -FilePath $exe -WindowStyle Hidden -WorkingDirectory $bundle -ArgumentList '--examples --out examples' -PassThru -Wait
    if ($p.ExitCode -ne 0) { throw "Example verification failed. See $env:UW_VISION_HOME" }
    $sample = Join-Path $examples 'ARV-2500.uwv'
    if ((Get-FileHash -LiteralPath $sample).Hash -ne (Get-FileHash -LiteralPath 'assets/initial.uwv').Hash) {
        throw 'The embedded example differs from the release solver. Check the studies and update assets/initial.uwv before building.'
    }
    foreach ($plan in 1,2) {
        $p = Start-Process -FilePath $exe -WindowStyle Hidden -WorkingDirectory $bundle -ArgumentList "--report --project examples/ARV-2500.uwv --plan $plan --out examples" -PassThru -Wait
        if ($p.ExitCode -ne 0) {throw "Cannot render report for plan $plan. See $env:UW_VISION_HOME"}
    }
    foreach ($command in @(
        '--word --quality 1 --project examples/ARV-2500.uwv --out examples',
        '--calibrate examples/rays-synthetic-640x360.csv --width 640 --height 360 --out examples'
    )){
        $p=Start-Process -FilePath $exe -WindowStyle Hidden -WorkingDirectory $bundle -ArgumentList $command -PassThru -Wait
        if ($p.ExitCode -ne 0) { throw "Cannot export example. See $env:UW_VISION_HOME" }
    }
    # The two sets are rendered by the simulator. Only explicitly named entries
    # are copied below. An arbitrary recording folder must not end up in the ZIP.
    $mediaRoot=Join-Path $root 'out/videos'
    foreach ($profile in @('1 125','0 30')){
        $q,$count=$profile.Split(' ')
        $out=Join-Path $root "out/uw-packaging/demo-$q"
        $p=Start-Process -FilePath $exe -WindowStyle Hidden -WorkingDirectory $root -ArgumentList "--camera-demo --quality $q --frames $count --out out/uw-packaging/demo-$q" -PassThru -Wait
        if ($p.ExitCode -ne 0) { throw "Cannot generate example video frames. See $env:UW_VISION_HOME" }
        $segment=(Get-Content -LiteralPath (Join-Path $out 'take.txt') -Raw -Encoding utf8).Trim()
        if([IO.Path]::GetFileName($segment) -ne $segment -or $segment -in '.','..',''){throw 'Invalid sample recording.'}
        $generated=Join-Path $out $segment
        if ($q -eq '1'){
            & (Join-Path $PSScriptRoot 'videos.ps1') -Recording $generated -Output $mediaRoot
        }else{
            $take=$generated
        }
    }
    $metaRec=Get-Content -LiteralPath (Join-Path $take 'recording.uwrec') -Raw | ConvertFrom-Json
    $slots=@('C01','C02','C03','C04','C05','C06','C07','C08','C09','M01')
    if ($metaRec.source -ne '仿真' -or $metaRec.quality -ne 0 -or ($metaRec.slots -join ',') -cne ($slots -join ',') -or $metaRec.fps -ne 15) { throw 'Unexpected sample media.' }
    $initialHash=(Get-FileHash -LiteralPath $sample).Hash
    foreach($demo in @($mediaRoot,$take)){
        if ((Get-FileHash -LiteralPath (Join-Path $demo 'project.uwv')).Hash -ne $initialHash) {
            throw 'Media does not match the current reference project. Use -RegenerateMedia.'
        }
    }
    $copy=@('project.uwv','take/project.uwv','take/index.jsonl','take/recording.uwrec')
    foreach($id in $slots){$copy+=@("$id.mp4","$id-mask.png")}
    $folders=@('fusion')+@(1..10 | ForEach-Object { 'sensor-{0:00}' -f $_ })
    foreach($f in $folders){
        foreach($k in 0..29){ $copy+=('take/{0}/{1:00000000}.png' -f $f,$k) }
    }
    $mediaFiles=@()
    foreach ($entry in $copy) {
        $source=if($entry.StartsWith('take/')){ Join-Path $take $entry.Substring(5) }else{ Join-Path $mediaRoot $entry }
        $name='examples/videos/'+$entry
        $dest=Join-Path $bundle $name
        [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($dest))
        Copy-Item -LiteralPath $source -Destination $dest -Force
        $mediaFiles+=$name
    }
    $p=Start-Process -FilePath $exe -WindowStyle Hidden -WorkingDirectory $root -ArgumentList '--check-players --offline-only --input dist/UW-Vision-Studio/examples/videos --out out/uw-packaging/offline' -PassThru -Wait
    if($p.ExitCode -ne 0){throw 'Offline recordings did not pass the application checks.'}
    $meta = cargo metadata --locked --offline --format-version 1 --filter-platform $target | ConvertFrom-Json -AsHashtable -Depth 100
    if ($LASTEXITCODE -ne 0) {throw 'Could not enumerate build dependencies'}
    $notices = [System.Text.StringBuilder]::new()
    $release=($meta.packages|Where-Object {$_.name -eq 'uw-vision-studio' -and !$_.source}).version
    if (!$release -or [Diagnostics.FileVersionInfo]::GetVersionInfo($exe).ProductVersion -ne $release){throw 'Build and package versions differ.'}
    [void]$notices.AppendLine("UW Vision Studio $release - Windows x64 dependency inventory")
    [void]$notices.AppendLine("License notices distributed with locally resolved Cargo packages and fonts. Source archives are linked per version.")
    foreach ($pkg in ($meta.packages | Where-Object {$_.source} | Sort-Object name,version)) {
        [void]$notices.AppendLine("")
        [void]$notices.AppendLine("=== $($pkg.name) $($pkg.version)  $($pkg.license) ===")
        [void]$notices.AppendLine("https://crates.io/crates/$($pkg.name)/$($pkg.version)")
        if ($pkg.repository) {[void]$notices.AppendLine($pkg.repository)}
        foreach ($author in $pkg.authors) {[void]$notices.AppendLine($author)}
        $folder = Split-Path -LiteralPath $pkg.manifest_path
        $matchesLicense = Get-ChildItem -LiteralPath $folder -File | Where-Object {$_.Name -match '^(LICENSE|COPYING|NOTICE|LICENCE|UNLICENSE)([-._].+)?$'}
        if ($pkg.name -eq 'epaint_default_fonts') {
            $matchesLicense = @($matchesLicense) + @(Get-ChildItem -LiteralPath $folder -Recurse -Filter '*.txt' -File)
        }
        foreach ($file in $matchesLicense) {
            if ($file.Length -gt 0 -and $file.Length -lt 180000) {
                [void]$notices.AppendLine($file.Name)
                [void]$notices.AppendLine([System.IO.File]::ReadAllText($file.FullName))
            }
        }
    }
    $notices.ToString() | Set-Content -LiteralPath (Join-Path $bundle 'THIRD-PARTY-NOTICES.txt') -Encoding utf8
    $zip = Join-Path $binRoot 'UW-Vision-Studio-win-x64.zip'
    # Only archive named release files. Never include user-created projects.
    $manifest=Get-Content -LiteralPath (Join-Path $examples 'results.json') -Raw | ConvertFrom-Json -Depth 100
    $items=@('UW-Vision-Studio.exe','使用指南.md','快速开始.txt','THIRD-PARTY-NOTICES.txt',
             'examples/ARV-2500.uwv','examples/inspection-48s.json','examples/results.json',
             'examples/UW-Assessment-01.html','examples/UW-Assessment-02.html')
    $items+=@('更新记录.md','examples/UW-Vision-Report.docx','examples/rays-synthetic-640x360.csv','examples/intrinsics.json')
    $items+=$mediaFiles
    $items+=@($manifest.layouts | ForEach-Object { 'examples/'+$_.file })
    foreach ($name in 'performance.json','performance.csv') {
        Copy-Item -LiteralPath (Join-Path $root "docs/benchmarks/$name") -Destination $examples -Force
        $items += "examples/$name"
    }
    # Build the guide from the just-generated playback data. Nothing in docs/ is mutated.
    & (Join-Path $PSScriptRoot 'tour.ps1') -Executable $exe
    Copy-Item -LiteralPath 'out/tour/UW-Vision-Studio.mp4' -Destination (Join-Path $bundle '操作演示.mp4') -Force
    Copy-Item -LiteralPath 'out/tour/guide.html' -Destination (Join-Path $bundle '操作图解.html') -Force
    $items += @('操作演示.mp4','操作图解.html')
    $archive = [System.IO.Compression.ZipArchive]::new([System.IO.File]::Create($zip),[System.IO.Compression.ZipArchiveMode]::Create,$false,[System.Text.Encoding]::UTF8)
    try {
        foreach ($file in $items) {
            $source = Join-Path $bundle $file
            [void][System.IO.Compression.ZipFileExtensions]::CreateEntryFromFile($archive,$source,("UW-Vision-Studio/"+$file),[System.IO.Compression.CompressionLevel]::Optimal)
        }
    } finally {$archive.Dispose()}
    $sha256 = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLowerInvariant()
    $checksum = $zip + '.sha256'
    ($sha256 + '  ' + [IO.Path]::GetFileName($zip)) | Set-Content -LiteralPath $checksum -Encoding ascii
    Get-Item -LiteralPath $exe,$zip,$checksum | Select-Object Name,Length
} finally {
    $env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS = $prev
    $env:UW_VISION_HOME = $prevData
    Pop-Location
}
