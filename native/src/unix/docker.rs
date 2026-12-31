//! What Docker's command line gets from this account, on macOS and Linux.
use std::{env,path::Path,process::Command};

/// The profile and the registry login of this account. No API keys, arbitrary PATH entries, DOCKER_HOST/CONTEXT, or
/// COMPOSE_FILE overrides.
pub fn environment(command:&mut Command,bin:&Path){
    command.env_clear();
    for name in ["HOME","USER","LOGNAME","TMPDIR","LANG"]{
        if let Some(value)=env::var_os(name){command.env(name,value);}
    }
    if let Ok(path)=env::join_paths([bin,Path::new("/usr/bin"),Path::new("/bin"),Path::new("/usr/sbin"),Path::new("/sbin")]){command.env("PATH",path);}
}
