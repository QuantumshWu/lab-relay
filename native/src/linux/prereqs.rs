//! Docker Engine is all that a server needs. Whoever manages the server installs it, LabTwin only looks.
use serde_json::{Value,json};

pub fn inspect()->Value{
    let docker=crate::docker::handle("probe",&json!({})).unwrap_or(Value::Null);
    let ready=docker["engine"]==true&&docker["compose"]==true;
    json!({"installed":docker["installed"],"compose":docker["compose"],"engine":docker["engine"],"permissionDenied":docker["permissionDenied"]==true,
        "docker":docker["docker"],"next":if ready{"ready"}else{"manual"},"detail":docker["detail"],"rebootRequired":false,"busy":false,"starting":false})
}
pub fn perform(_:&str)->Result<Value,String>{Err("LabTwin 不改动服务器的系统。请由管理员在服务器上处理。".into())}
