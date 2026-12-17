#Requires -Version 7.0
# The default invocation is entirely local. A maintainer must explicitly request
# publication and separately authenticate Docker to the destination registry.
[CmdletBinding(SupportsShouldProcess=$true)]
param(
    [Parameter(Mandatory)][string]$Repository,
    [switch]$Publish,
    [string]$Archive=(Join-Path $env:LOCALAPPDATA 'LabRelay\images\labrelay-hermes-amd64.tar')
)
$ErrorActionPreference='Stop'
if($Repository -cnotmatch '^ghcr\.io/[a-z0-9][a-z0-9-]{0,38}/[a-z0-9][a-z0-9._-]{0,119}$'){
    throw 'Expected ghcr.io/owner/package in lowercase, with no tag.'
}
$base=Split-Path -Parent $PSScriptRoot
$release=Get-Content -Raw -LiteralPath (Join-Path $base 'native/src/image.rs')
function Get-ImageConstant([string]$name) {
    if($release -cmatch ('pub const '+$name+':&str="([^"]+)";')){return $Matches[1]}
    throw "Release constant missing $name"
}
$tag=Get-ImageConstant TAG
$expected=Get-ImageConstant MANIFEST
$hash=Get-ImageConstant TAR_HASH
if($expected -cnotmatch '^sha256:[0-9a-f]{64}$' -or $hash -cnotmatch '^[0-9a-f]{64}$'){throw 'Invalid pins.'}
if((Get-Item -LiteralPath $Archive).Attributes -band [IO.FileAttributes]::ReparsePoint){throw 'Use a regular archive file.'}
if((Get-FileHash -Algorithm SHA256 -LiteralPath $Archive).Hash -ne $hash){throw 'Archive hash mismatch. No image was published.'}
$docker=@("$env:LOCALAPPDATA\Programs\DockerDesktop\resources\bin\docker.exe","$env:ProgramFiles\Docker\Docker\resources\bin\docker.exe") |
    Where-Object {Test-Path -LiteralPath $_ -PathType Leaf} |Select-Object -First 1
if(!$docker){throw 'Docker Desktop is required on this Windows publishing host.'}
$env:PATH=(Split-Path -Parent $docker)+';'+$env:PATH
$local=@('--host','npipe:////./pipe/docker_engine')
$target=$Repository+':'+$tag.Split(':')[-1]
$source=$tag.Split(':')[0]+'@'+$expected
function Assert-ImageDigest([string]$ref){
    $actual=& $docker @local image inspect $ref --format '{{.Descriptor.Digest}}'
    if($LASTEXITCODE -ne 0 -or $actual -cne $expected){
        throw 'Expected the exact archived manifest on Docker Desktop. Import the pinned TAR in a clean image store first.'
    }
}
Assert-ImageDigest $tag
Assert-ImageDigest $source
$channel=Join-Path $base 'assets/image/channel.json'
$payload=([ordered]@{repository=$Repository;digest=$expected}|ConvertTo-Json -Compress)
Write-Output "Verified archive and local image $source"
Write-Output "Target $target"
Write-Output $payload
if(!$Publish){
    Write-Output 'Dry run complete. No network push or file change.'
    return
}
if(!$PSCmdlet.ShouldProcess($target,'Publish verified software-only container image and record digest')){return}
# This reference contains a content hash, never the latest local build or a
# mutable developer image. Never build or commit an instance from here.
$present=& $docker @local image ls --quiet --filter "reference=$target"
if($LASTEXITCODE -ne 0){throw 'Unable to check target.'}
if($present){Assert-ImageDigest $target}
& $docker @local image tag $source $target
if($LASTEXITCODE -ne 0){throw 'Could not tag image.'}
Assert-ImageDigest $target
& $docker @local image push $target
if($LASTEXITCODE -ne 0){throw 'Push failed. No channel update.'}
& $docker @local image pull --platform linux/amd64 "$Repository@$expected"
if($LASTEXITCODE -ne 0){throw 'Could not verify exact uploaded manifest. No channel update.'}
Assert-ImageDigest "$Repository@$expected"
[IO.File]::WriteAllText($channel, $payload+[char]10, [Text.UTF8Encoding]::new($false))
Write-Output 'Channel pinned. Rebuild, verify and sign the member EXE before distributing it.'
