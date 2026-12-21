param([string]$Action='build',[string]$Filter='',[switch]$Team)
$ErrorActionPreference='Stop'
if($Team){
  if(!$env:LABTWIN_TEAM_FILE -or !$env:LABRELAY_STAGE_DIR){throw 'Use npm run build:team for an internal copy.'}
}else{
  # An inherited local path must never opt a public build into a team invite.
  $env:LABTWIN_TEAM_FILE=$null
}
$repo=Split-Path -Parent $PSScriptRoot
$tools=if($env:ZLC_V3_TOOLS){$env:ZLC_V3_TOOLS}else{Join-Path (Split-Path -Parent $repo) 'Zou_lab_control_v3\.tools'}
$rust=Join-Path $tools 'rust-1.99.1-x86_64-pc-windows-gnu'
$cache=Join-Path $env:LOCALAPPDATA 'LabRelay-build'
$env:CARGO_TARGET_DIR=Join-Path $cache 'target'
$target='x86_64-pc-windows-msvc'
if(Test-Path (Join-Path $rust 'bin\cargo.exe')) {
  $env:PATH="$rust\bin;$rust\lib\rustlib\x86_64-pc-windows-gnu\bin;$env:PATH"
  $env:RUSTC=Join-Path $rust 'bin\rustc.exe'
  $env:CARGO_HOME=Join-Path $cache 'cargo'
  if(!(Test-Path (Join-Path $cache 'cache.ready'))){
    $reg=New-Item -ItemType Directory -Path (Join-Path $env:CARGO_HOME 'registry') -Force
    foreach($dir in 'index','cache') {Copy-Item -LiteralPath (Join-Path $tools "cargo-home\registry\$dir") -Destination $reg.FullName -Recurse -Force}
    New-Item -ItemType File -Path (Join-Path $cache 'cache.ready') -Force | Out-Null
  }
  $env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER=Join-Path $tools 'lld-link-1.99.1\lld-link.exe'
  $env:LIB=(@('crt\lib\x86_64','sdk\lib\um\x86_64','sdk\lib\ucrt\x86_64')|ForEach-Object {Join-Path (Join-Path $tools 'msvc-sdk') $_}) -join ';'
}
# Keep local account names and dependency paths out of distributed binaries.
# Encoded arguments also support a Windows profile containing spaces.
$rustFlags=@('-C','target-feature=+crt-static','-C','link-arg=/Brepro')
if($env:USERPROFILE){$rustFlags+="--remap-path-prefix=$env:USERPROFILE=/builder"}
if($env:CARGO_HOME){$rustFlags+="--remap-path-prefix=$env:CARGO_HOME=/cargo"}
$rustFlags+="--remap-path-prefix=$repo=/labtwin"
$env:CARGO_ENCODED_RUSTFLAGS=$rustFlags -join [char]31
$params=@($Action,'--manifest-path',(Join-Path $repo 'native\Cargo.toml'),'--target',$target,'--release','-j','4')
$params+='--locked'
if(Test-Path (Join-Path $rust 'bin\cargo.exe')){
  # New readers are part of the EXE. Fetch the pinned crates once on a
  # maintainer's first build, then keep using the offline cache.
  if(!(Test-Path "$env:CARGO_HOME\registry\cache\*\ruzstd-0.9.1.crate") -or
     !(Test-Path "$env:CARGO_HOME\registry\cache\*\twox-hash-2.1.5.crate")){
    cargo fetch --locked --manifest-path (Join-Path $repo 'native\Cargo.toml') --target $target
    if($LASTEXITCODE -ne 0){exit $LASTEXITCODE}
  }
  $params+='--offline'
}
if($Filter){$params+=$Filter}
cargo @params
if($LASTEXITCODE -ne 0){exit $LASTEXITCODE}
if($Action -eq 'build'){
  $dest=if($env:LABRELAY_STAGE_DIR){$env:LABRELAY_STAGE_DIR}else{Join-Path $repo 'dist/public'}
  New-Item -ItemType Directory -Path $dest -Force|Out-Null
  Copy-Item -LiteralPath (Join-Path $env:CARGO_TARGET_DIR "$target\release\lab-relay.exe") -Destination (Join-Path $dest 'LabTwin.exe') -Force
}
