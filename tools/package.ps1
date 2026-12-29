#Requires -Version 7.0
# Only the EXE is needed online. Never enumerate a member's dist/Knowledge,
# instance files, CLI profile, working volume or Docker build cache.
param([switch]$Offline,[string]$Archive,[switch]$Source,[string]$VerifyLog)
$ErrorActionPreference='Stop'
$base=Split-Path $PSScriptRoot -Parent
$ver=(Get-Content -Raw -LiteralPath (Join-Path $base 'package.json') | ConvertFrom-Json).version
if($ver -notmatch '^\d+\.\d+\.\d+$'){throw 'Invalid version.'}
$dist=Join-Path $base 'dist/public'
$exe=Join-Path $dist 'LabTwin.exe'
$hash=(Get-FileHash -LiteralPath $exe).Hash.ToLowerInvariant()
$pin=Get-Content -Raw -LiteralPath (Join-Path $base 'assets/image/channel.json') | ConvertFrom-Json
$meta=& $exe --image-info | Out-String | ConvertFrom-Json
if($meta.teamInvite -ne $false){throw 'Only a verified public build can be packaged. Do not publish a team invitation.'}
if($LASTEXITCODE -or $meta.registry -cne ($pin.repository+'@'+$pin.digest) -or
   $meta.archiveHash -cne $pin.amd64.archive_hash -or $meta.archiveName -cnotmatch '^labtwin-linux-amd64-\d+\.\d+\.\d+-r\d+\.tar$'){
    throw 'Client and published image differ.'
}
if(!$VerifyLog){$VerifyLog=Join-Path $base 'build/verified-exe.sha256'}
$proof=Get-Content -Raw -LiteralPath $VerifyLog
if(!$proof.Contains("LabTwin.exe SHA-256 $hash")){throw 'Run npm run verify for this exact EXE first.'}
$named="LabTwin-$ver.exe"
Copy-Item -LiteralPath $exe -Destination (Join-Path $dist $named) -Force
$checks=@("$hash  $named","$hash  LabTwin.exe")
if($Source){
    if(git -C $base status --porcelain --untracked-files=no){throw 'Commit verified source first.'}
    $src=Join-Path $dist "LabTwin-$ver-source.zip"
    if(Test-Path -LiteralPath $src){throw 'A source package with this version already exists.'}
    git -C $base archive --format=zip --prefix=lab-relay/ -o $src HEAD -- .github .gitignore .gitattributes ui native docs tools assets tests package.json package-lock.json tsconfig.json README.md THIRD-PARTY-NOTICES.txt VERIFICATION.md
    if($LASTEXITCODE){throw 'Source archive failed.'}
    $checks+=((Get-FileHash -LiteralPath $src).Hash.ToLowerInvariant()+'  '+[IO.Path]::GetFileName($src))
}
$checks|Set-Content -LiteralPath (Join-Path $dist 'SHA256SUMS.txt') -Encoding ascii
Write-Output "Standalone Windows x64 $exe $hash"
if(!$Offline){return}
if(!$Archive){$Archive=$meta.archive}
if(!$Archive -or (Get-FileHash -LiteralPath $Archive).Hash -ne $meta.archiveHash){throw 'Missing or invalid offline TAR.'}
$folder=Join-Path $env:LOCALAPPDATA 'LabTwin\packages'
New-Item -ItemType Directory -Path $folder -Force|Out-Null
$out=Join-Path $folder "LabTwin-$ver-Offline-Windows-x64.zip"
$files=[ordered]@{$named=$exe}
$files[$meta.archiveName]=(Resolve-Path -LiteralPath $Archive).Path
$z=[IO.Compression.ZipFile]::Open($out,[IO.Compression.ZipArchiveMode]::Create)
try{
    foreach($k in $files.Keys){
        [IO.Compression.ZipFileExtensions]::CreateEntryFromFile($z,$files[$k],$k,[IO.Compression.CompressionLevel]::NoCompression)|Out-Null
    }
}finally{$z.Dispose()}
$z=[IO.Compression.ZipFile]::OpenRead($out)
try{
    if($z.Entries.Count -ne 2){throw 'Unexpected contents.'}
    foreach($k in $files.Keys){
        $s=$z.GetEntry($k).Open()
        $expected=if($k -eq $named){$hash}else{$meta.archiveHash}
        try{if((Get-FileHash -InputStream $s).Hash -ne $expected){throw "Digest mismatch in $k"}}finally{$s.Dispose()}
    }
}finally{$z.Dispose()}
$sum=(Get-FileHash -LiteralPath $out).Hash.ToLowerInvariant()
"$sum  $([IO.Path]::GetFileName($out))"|Set-Content -LiteralPath "$out.sha256" -Encoding ascii
Write-Output "Verified offline package $out $sum"
