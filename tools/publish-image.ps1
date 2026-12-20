#Requires -Version 7.0
# Re-publish an already verified manifest only. For a new runtime, use the
# repository's manual publish-runtime job and tools/lock_release.py.
[CmdletBinding(SupportsShouldProcess=$true)]
param([string]$Repository, [switch]$Publish, [string]$Archive)
$ErrorActionPreference='Stop'
$base=Split-Path -Parent $PSScriptRoot
$pin=Get-Content -Raw -LiteralPath (Join-Path $base 'assets/image/channel.json') | ConvertFrom-Json
$release=Get-Content -Raw -LiteralPath (Join-Path $base 'native/src/image.rs')
function Get-ImageConstant([string]$name) {
    if($release -cmatch ('pub const '+$name+':&str="([^"]+)";')){return $Matches[1]}
    throw "Release constant missing $name"
}
$tag=Get-ImageConstant TAG
if(!$Repository){$Repository=$pin.repository}
if($Repository -cne (Get-ImageConstant REPOSITORY) -or $pin.repository -cne $Repository -or
   !$tag.StartsWith($Repository+':') -or $pin.digest -cnotmatch '^sha256:[0-9a-f]{64}$' -or
   $pin.archive_hash -cnotmatch '^[a-f0-9]{64}$'){throw 'Unexpected registry or release lock.'}
if(!$Archive){$Archive=Join-Path $env:LOCALAPPDATA ('LabTwin\images\'+(Get-ImageConstant TAR))}
if((Get-Item -LiteralPath $Archive).Attributes -band [IO.FileAttributes]::ReparsePoint){throw 'Use a regular archive file.'}
if((Get-FileHash -LiteralPath $Archive).Hash -ne $pin.archive_hash){throw 'Archive hash mismatch.'}
$docker=@("$env:LOCALAPPDATA\Programs\DockerDesktop\resources\bin\docker.exe","$env:ProgramFiles\Docker\Docker\resources\bin\docker.exe") |
    Where-Object {Test-Path -LiteralPath $_ -PathType Leaf} | Select-Object -First 1
if(!$docker){throw 'Docker Desktop is required.'}
$local=@('--host','npipe:////./pipe/docker_engine')
function Assert-ImageDigest([string]$ref){
    $raw=& $docker @local image inspect $ref --format '{{json .Descriptor}}'
    if($LASTEXITCODE -ne 0 -or ($raw|ConvertFrom-Json).digest -cne $pin.digest){
        throw 'Expected the pinned manifest in the Docker Desktop containerd image store.'
    }
}
Assert-ImageDigest $tag
Write-Output "Verified archive and local manifest $tag $($pin.digest)"
if(!$Publish){Write-Output 'Dry run only. No registry or file changes.';return}
if(!$PSCmdlet.ShouldProcess($tag,'Publish verified public runtime')){return}
& $docker @local image push $tag
if($LASTEXITCODE){throw 'Push failed.'}
$source=$Repository+'@'+$pin.digest
& $docker @local image pull --platform linux/amd64 $source
if($LASTEXITCODE){throw 'Could not verify published manifest.'}
Assert-ImageDigest $source
Write-Output "Verified $source"
