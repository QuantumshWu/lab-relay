#Requires -Version 7.0
# Zip only project areas and the verified application, never user profiles.
param([switch]$Offline)
$ErrorActionPreference='Stop'
$base=Split-Path $PSScriptRoot -Parent
Set-Location -LiteralPath $base
$ver=(Get-Content -Raw -LiteralPath package.json|ConvertFrom-Json).version
if($ver -notmatch '^\d+\.\d+\.\d+$'){throw 'invalid version'}
$dist=Join-Path $base 'dist'
$exe=Join-Path $dist 'LabRelay.exe'
$src=Join-Path $dist "LabRelay-$ver-source.zip"
$zip=Join-Path $dist "LabRelay-$ver-Windows-x64.zip"
$log=Get-Content -LiteralPath "build/verify06.log" -Encoding utf8 -Raw
$hash=(Get-FileHash -LiteralPath $exe).Hash.ToLowerInvariant()
if(!$log.Contains("LabRelay.exe SHA-256 $hash") -or !$log.Contains("PASS: real WebView, native protocol bridge, prompt, checkpoint and approvals") -or !$log.Contains("PASS: real WebView -> real Codex tools") -or !$log.Contains("PASS: removed disposable projects only") -or !$log.Contains("PASS: closed GUI -> Feishu event -> Hermes -> local codex") -or !$log.Contains("PASS: qr, handoff to Feishu") -or !$log.Contains("PASS: !run direct command and nonzero exit") -or !$log.Contains("PASS: resumed interrupted setup")){throw "Run full verification before packaging"}
Copy-Item -LiteralPath build/window-normal.png -Destination dist/preview.png -Force
Copy-Item -LiteralPath build/journey-assistant.png -Destination dist/agent-interaction.png -Force
Copy-Item -LiteralPath build/journey-quickbinding.png -Destination dist/feishu-binding.png -Force
Copy-Item -LiteralPath build/journey-quickresume.png -Destination dist/resume.png -Force
$inc=Get-ChildItem -LiteralPath 'ui','assets','tools','tests','docs','native' -File -Recurse | Where-Object { $_.FullName -notmatch '[\\/](?:__pycache__|target)[\\/]' }
$inc+=Get-Item -LiteralPath '.gitignore','.gitattributes','package.json','package-lock.json','tsconfig.json','README.md','VERIFICATION.md','THIRD-PARTY-NOTICES.txt'
Add-Type -AssemblyName System.IO.Compression.FileSystem
$z=[IO.Compression.ZipFile]::Open($src,[IO.Compression.ZipArchiveMode]::Create)
try{foreach($f in $inc){
 $rel=[IO.Path]::GetRelativePath($base,$f.FullName).Replace('\','/')
 if ($rel -match '(?:^|/)(\.env|state|target|__pycache__)(?:/|$)|\.(?:pem|key|pfx|cs|xaml|exe|log|tar|whl|zip|pyc)$'){throw $rel}
 [IO.Compression.ZipFileExtensions]::CreateEntryFromFile($z,$f.FullName,"lab-relay/$rel") | Out-Null
}}finally{$z.Dispose()}
$z=[IO.Compression.ZipFile]::Open($zip,[IO.Compression.ZipArchiveMode]::Create)
try{
 $inputFiles=@{'LabRelay.exe'=$exe; '快速入门.md'='docs/start.md'; 'THIRD-PARTY-NOTICES.txt'='THIRD-PARTY-NOTICES.txt'}
 foreach($k in $inputFiles.Keys){[IO.Compression.ZipFileExtensions]::CreateEntryFromFile($z,(Resolve-Path -LiteralPath $inputFiles[$k]).Path,$k)|Out-Null}
}finally{$z.Dispose()}
foreach($item in @($src,$zip)){
 $z=[IO.Compression.ZipFile]::OpenRead($item)
 try{
  if($item -eq $src){
   foreach($entry in 'native/launch.manifest','native/src/frame.rs','ui/agent.ts','ui/chrome.ts','ui/zlc/title_bar.css','ui/zlc/title_bar.ts','tests/window_probe.py','native/src/output.rs','native/src/prereqs.rs','tests/journey.py','tests/quick.py','tests/quick.js','tests/model_client.py','native/src/jobs/quick.rs','native/src/model.rs','assets/runtime/policy/worker.py','assets/runtime/policy/lab_shell.py','assets/runtime/policy/provider.py','docs/verification.md','tests/pilot.py','assets/image/Dockerfile','assets/image/overlay.tar.gz','assets/image/channel.json','native/src/image.rs','native/src/jobs/session.rs','assets/runtime/policy/bind_feishu.py','assets/guides/windows.md','tools/publish-image.ps1','ui/host.ts'){if(!$z.GetEntry("lab-relay/$entry")){throw $entry}}
   if(@($z.Entries|Where-Object FullName -like '*/assets/skills/*/SKILL.md').Count -ne 6){throw "skills mismatch"}
  }else{
   $s=$z.GetEntry("LabRelay.exe").Open()
   try{if((Get-FileHash -InputStream $s).Hash -ne $hash){throw "digest mismatch"}}finally{$s.Dispose()}
  }
  "$($z.Entries.Count) files verified"
 }finally{$z.Dispose()}
}
Get-FileHash -LiteralPath $src,$zip,$exe |ForEach-Object {"$($_.Hash.ToLower())  $([IO.Path]::GetFileName($_.Path))"}|Set-Content .\dist\SHA256SUMS.txt -Encoding ascii
Get-ChildItem -LiteralPath $dist|Select-Object Name,Length
if($Offline){
    $tag='labrelay-hermes-amd64.tar'
    $archive=Join-Path $env:LOCALAPPDATA "LabRelay\images\$tag"
    $manifest=& $exe --image-info |Out-String|ConvertFrom-Json
    if($LASTEXITCODE -ne 0 -or $manifest.archiveHash -notmatch '^[0-9a-f]{64}$'){throw 'Unknown image'}
    if((Get-FileHash -LiteralPath $archive).Hash -ne $manifest.archiveHash){throw 'Invalid offline image'}
    $folder=Join-Path $env:LOCALAPPDATA 'LabRelay\packages'
    New-Item -ItemType Directory -Path $folder -Force |Out-Null
    $out=Join-Path $folder "LabRelay-$ver-Offline-Windows-x64.zip"
    $z=[IO.Compression.ZipFile]::Open($out,[IO.Compression.ZipArchiveMode]::Create)
    try{
        foreach($k in $inputFiles.Keys){
            [IO.Compression.ZipFileExtensions]::CreateEntryFromFile($z,(Resolve-Path -LiteralPath $inputFiles[$k]).Path,$k)|Out-Null
        }
        [IO.Compression.ZipFileExtensions]::CreateEntryFromFile($z,$archive,$tag,[IO.Compression.CompressionLevel]::NoCompression)|Out-Null
    }finally{$z.Dispose()}
    $z=[IO.Compression.ZipFile]::OpenRead($out)
    try{
        if($z.Entries.Count -ne 4){throw 'Offline archive entry count'}
        foreach($key in @('LabRelay.exe',$tag)){
            $s=$z.GetEntry($key).Open()
            $expected=if($key -eq $tag){$manifest.archiveHash}else{$hash}
            try{if((Get-FileHash -InputStream $s).Hash -ne $expected){throw "Digest mismatch in $key"}}finally{$s.Dispose()}
        }
    }finally{$z.Dispose()}
    $sum=(Get-FileHash -LiteralPath $out).Hash.ToLowerInvariant()
    "$sum  $([IO.Path]::GetFileName($out))"|Set-Content -LiteralPath "$out.sha256" -Encoding ascii
    Write-Output "Verified complete kit $out $sum"
}
