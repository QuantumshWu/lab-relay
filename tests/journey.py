"""Isolated walkthrough of the Windows LabRelay wizard.

Run after a release build on the Windows build machine. Uses a test build
with the real GUI, IPC, MCP bridge, approvals, job runner, Docker adapter and
local storage. Only the model, prerequisites, Docker and Feishu are simulated.
No user desktop, real account, installations or external connections required.
"""
import ctypes as c
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time
import uuid
from concurrent.futures import ThreadPoolExecutor

import window_probe as win

ROOT = win.ROOT
INSTANCE = "journey-film"
FAKE_PREREQS = r'''
use serde_json::{Value, json};
use std::path::Path;
fn dir()->&'static Path { Path::new(env!("JOURNEY_ROOT")) }
pub fn assert_fixture(){
    let dir=dir();
    assert!(dir.join("is-fixture").is_file());
    assert_eq!(std::env::current_exe().unwrap(),dir.join("LabRelay.exe"));
    for k in ["LABRELAY_HOME","CODEX_HOME","USERPROFILE","LOCALAPPDATA","ProgramFiles"]{
        assert_eq!(std::env::var_os(k).unwrap(),dir.join(k).as_os_str());
    }
}
pub fn busy()->bool{false}
pub fn inspect()->Value{
    let ready=dir().join("docker_start").is_file();
    let installed=dir().join("docker_install").is_file();
    let wsl=dir().join("wsl_install").is_file();
    let next=if !wsl{"wsl_install"}else if !installed{"docker_install"}else if !ready{"docker_start"}else{"ready"};
    json!({"busy":false,"next":next,"wsl":wsl,"installed":installed,"compose":installed,
        "engine":ready,"winget":true,"rebootRequired":false,"detail":"模拟检查，仅供界面验收。"})
}
pub fn perform(name:&str)->Result<Value,String>{
    if !matches!(name,"wsl_install"|"docker_install"|"docker_start") || inspect()["next"]!=name {
        return Err("Unexpected order or action".into())
    }
    std::fs::write(dir().join(name), "simulated").map_err(|_| "fixture failure")?;
    Ok(inspect())
}
'''
SHIM = r'''
fn main() {
    let exe=std::env::current_exe().unwrap();
    let name=exe.file_name().unwrap();
    if name!="codex.exe" && name!="docker.exe" { std::process::exit(2); }
    let status=std::process::Command::new(env!("FIXTURE_PYTHON"))
        .args(["-I","-B","-S","-X","utf8",env!("FIXTURE_SCRIPT")])
        .arg(name).args(std::env::args_os().skip(1))
        .status().expect("fixture process");
    std::process::exit(status.code().unwrap_or(1));
}
'''
RECEIVER = r'''
          if let Some(stage)=msg.body().strip_prefix("journey:"){
              use std::io::Write;
              let path=std::path::Path::new(env!("JOURNEY_ROOT")).join("events");
              let mut f=std::fs::OpenOptions::new().create(true).append(true).open(path).unwrap();
              writeln!(&mut f,"{}",stage).unwrap();
              return;
          }
'''


def build(tmp, pilot=False):
    win.require(tmp.is_dir() and not any(tmp.iterdir()), "Need a fresh temporary directory")
    project = ROOT
    tools = Path(os.getenv("ZLC_V3_TOOLS", project.parent / "Zou_lab_control_v3" / ".tools"))
    cache = Path(os.environ["LOCALAPPDATA"]) / "LabRelay-build/target"
    release = cache / "x86_64-pc-windows-msvc/release"
    deps = release / "deps"
    src = tmp / "native/src"
    shutil.copytree(project / "native/src", src)
    shutil.copytree(project / "assets/image", tmp / "assets/image")
    # Remove every real installer and privilege-elevation code path before rustc
    # runs. main() below requires a symbol that ONLY the replacement provides.
    (src / "prereqs.rs").write_text(FAKE_PREREQS, encoding="utf8")
    path = src / "docker.rs"
    text = path.read_text(encoding="utf8")
    head = text.index("fn executable()")
    tail = text.index("fn cli(", head)
    text = text[:head] + '''
fn executable() -> Option<PathBuf> {
    let p=PathBuf::from(env!("JOURNEY_ROOT"));
    if !p.join("docker_install").is_file(){return None}
    let shim=p.join("ProgramFiles/Docker/Docker/resources/bin/docker.exe");
    if std::fs::read(&shim).ok()?!=std::fs::read(p.join("codex.exe")).ok()? {return None}
    Some(shim)
}
''' + text[tail:]
    path.write_text(text, encoding="utf8")
    # Only the fixture executable is discoverable, even on hosts with an MSIX CLI.
    path = src / "cli.rs"
    text = path.read_text(encoding="utf8")
    head = text.index("fn candidates(kind: Kind)")
    tail = text.index("#[derive(Debug)]", head)
    text = text[:head] + '''
fn candidates(kind: Kind) -> Vec<PathBuf> {
    if kind==Kind::Codex {vec![PathBuf::from(env!("JOURNEY_ROOT")).join("codex.exe")]}
    else {vec![]}
}
''' + text[tail:]
    path.write_text(text, encoding="utf8")
    # For the opt-in pilot use the real adapters with an isolated home. The
    # local agent's model is a deterministic loopback server and the gateway
    # has no external network. The installer code is unreachable in both.
    if pilot:
        for module in ("docker.rs", "cli.rs"):
            shutil.copyfile(project / "native/src" / module, src / module)
        code=(project/"native/src/prereqs.rs").read_text(encoding="utf8")
        code=code[:code.index("pub fn perform(")].replace("sync::mpsc, ","")+"""
pub fn perform(_: &str) -> Result<Value,String> {Err("No installers in QA".into())}
pub fn assert_fixture(){
    let dir=std::path::Path::new(env!("JOURNEY_ROOT"));
    assert!(dir.join("is-fixture").is_file());
    for key in ["LABRELAY_HOME", "CODEX_HOME", "USERPROFILE"]{
        assert_eq!(std::env::var_os(key).unwrap(),dir.join(key).as_os_str());
    }
}
"""
        if pilot=="live":
            code=code.replace('["LABRELAY_HOME", "CODEX_HOME", "USERPROFILE"]','["LABRELAY_HOME", "USERPROFILE"]')
        (src/"prereqs.rs").write_text(code,encoding="utf8")
    # The driver clicks real controls. Only a one-way trace is added to IPC.
    if pilot:
        core=(ROOT/"tests/journey.js").read_text(encoding="utf8").split("  try{\n    if(resumed)")[0]
        script = "tests/quick.js" if pilot in ("quick","live","quick-claude") else "tests/pilot.js"
        (src/"journey.js").write_text(core+(ROOT/script).read_text(encoding="utf8").replace("PILOT_ID","pilot-"+tmp.name[-12:]).replace("PILOT_ASSISTANT","Claude Code" if pilot=="quick-claude" else "Codex"),encoding="utf8")
    else:
        shutil.copyfile(ROOT / "tests/journey.js", src / "journey.js")
    path = src / "main.rs"
    text = path.read_text(encoding="utf8")
    needle = ".with_ipc_handler(move|msg|{"
    win.require(text.count(needle)==1, "Review changed IPC registration")
    win.require(text.count("fn main(){") == 1, "Review changed entry point")
    text = text.replace("fn main(){", "fn main(){prereqs::assert_fixture();")
    if pilot:
        old='PathBuf::from(env::var_os("LOCALAPPDATA").ok_or("缺少本机应用目录")?).join("LabRelay")'
        win.require(text.count(old)==1,"Review the test data directory")
        text=text.replace(old,'PathBuf::from(env!("JOURNEY_ROOT")).join("LOCALAPPDATA/LabRelay")')
    init = r'''.with_initialization_script(&format!("const journeyFixture=true,resumed={},postpone={};\n{}",
            std::env::var_os("JOURNEY_RESUME").is_some(),std::env::var_os("JOURNEY_POSTPONE").is_some(),include_str!("journey.js")))'''
    path.write_text(text.replace(needle, init + needle + RECEIVER), encoding="utf8")
    fixture = tmp / "journey_fixture.py"
    shutil.copyfile(ROOT / "tests/journey_fixture.py", fixture)
    (tmp / "is-fixture").touch()
    exe = tmp / "LabRelay.exe"
    args = [tools / "rust-1.99.1-x86_64-pc-windows-gnu/bin/rustc.exe", "--edition=2024", "--target",
            "x86_64-pc-windows-msvc", "-C", "target-feature=+crt-static",
            "-C", "link-arg=/ignore:4099", "-C", "link-arg=/debug:none", "-C",
            f"linker={tools/'lld-link-1.99.1/lld-link.exe'}", "-L", f"dependency={deps}",
            "-L", f"dependency={cache/'release/deps'}"]
    for name in ["serde_json", "serde", "windows_sys", "base64", "sha2", "wry", "tao"]:
        dep = max(deps.glob(f"lib{name}-*.rlib"), key=lambda x: x.stat().st_mtime)
        args.extend(["--extern", f"{name}={dep}"])
    compiler_env = os.environ.copy()
    compiler_env["OUT_DIR"] = str(max((release / "build").glob("lab-relay-*/out/assets.rs"),
                                      key=lambda x: x.stat().st_mtime).parent)
    if pilot in ("quick","live","quick-claude"):
        # Compile a network-disabled QA pack with synthetic Feishu transport. No internet transport,
        # external auth or persistent restart policy exists in this test build.
        folder=Path(compiler_env["OUT_DIR"])
        config=(folder/"assets.rs").read_text(encoding="utf8").splitlines()
        for rel in ["compose.yaml","policy/bind_feishu.py","policy/feishu_link.py"]:
            data=(project/"assets/runtime"/rel).read_text(encoding="utf8")
            dest=tmp/Path(rel).name
            if rel=="compose.yaml":
                assert data.count("    restart: unless-stopped")==2
                data=data.replace("    restart: unless-stopped","    restart: 'no'\n    network_mode: none")
            elif rel=="policy/feishu_link.py":
                # This source is embedded in the sealed test copy only. It
                # exercises the SDK event filter with failed -> ready events.
                assert "logger.addFilter(LinkFilter())" in data
                data=data.replace("logger.addFilter(LinkFilter())", """probe=LinkFilter()
        probe.filter(logging.LogRecord("Lark",40,"",0,"connect failed, err: test",(),None))
        publish(name="Local QA bot")
        probe.filter(logging.LogRecord("Lark",20,"",0,"connected to wss://test.invalid/socket",(),None))""")
            else:
                data=data.replace("            from plugins.feishu import adapter","""            from plugins.feishu import adapter
            adapter.probe_bot = lambda app,key,domain: app.startswith("cli_fixture") and key=="qa_synthetic_only"
            adapter._init_registration = lambda domain: None
            adapter._begin_registration = lambda domain: dict(device_code="test-only", qr_url="https://accounts.feishu.cn/accounts/test",interval=1,expire_in=20)
            def fixture_poll(**args):
                import time
                time.sleep(2)
                return dict(app_id="cli_fixture_qr",app_secret="qa_synthetic_only",domain="feishu",open_id="ou_permitted_fixture")
            adapter._poll_registration=fixture_poll""")
            dest.write_text(data,encoding="utf8",newline="\n")
            index=next(i for i,line in enumerate(config) if line.startswith('("'+rel+'",'))
            config[index]='("'+rel+'", include_bytes!(r#"'+str(dest)+'"#)),'
        (tmp/"assets.rs").write_text("\n".join(config),encoding="utf8")
        shutil.copyfile(folder/"icon.res",tmp/"icon.res")
        compiler_env["OUT_DIR"]=str(tmp)
    compiler_env["LIB"] = ";".join(str(tools / "msvc-sdk" / x) for x in
                                   ("crt/lib/x86_64", "sdk/lib/um/x86_64", "sdk/lib/ucrt/x86_64"))
    compiler_env["CARGO_PKG_VERSION"] = json.loads((project / "package.json").read_text(encoding="utf8"))["version"]
    compiler_env.update(JOURNEY_ROOT=str(tmp),FIXTURE_PYTHON=sys.executable,FIXTURE_SCRIPT=str(fixture))
    (src / "shim.rs").write_text(SHIM, encoding="utf8")
    subprocess.run(args[:args.index("-L")] + [src / "shim.rs", "-o", tmp / "codex.exe"], cwd=tmp, env=compiler_env, check=True)
    docker = tmp / "ProgramFiles/Docker/Docker/resources/bin/docker.exe"
    docker.parent.mkdir(parents=True)
    shutil.copyfile(tmp / "codex.exe", docker)
    args += ["-C", f"link-arg={Path(compiler_env['OUT_DIR'])/'icon.res'}", "-A", "dead_code"]
    subprocess.run(args + [src/"main.rs","-o",exe], cwd=tmp, env=compiler_env, check=True)
    return exe


def launch(copy, home, desktop, phase, pilot=None):
    win.require(copy == home / "LabRelay.exe" and (home / "is-fixture").exists(),
                "Must run the instrumented fixture copy")
    web = home / f"webview-{phase}"
    web.mkdir()
    env = {k: os.environ[k] for k in (
        "SystemRoot", "SystemDrive", "WINDIR", "ProgramFiles(x86)", "OS",
        "PROCESSOR_ARCHITECTURE", "NUMBER_OF_PROCESSORS", "COMSPEC", "PATHEXT"
    ) if k in os.environ}
    for key in ("HOME", "USERPROFILE", "LOCALAPPDATA", "APPDATA", "TEMP", "TMP",
                "ProgramFiles", "ProgramData", "LABRELAY_HOME", "CODEX_HOME", "CLAUDE_CONFIG_DIR"):
        p = home / key
        p.mkdir(exist_ok=True)
        env[key] = str(p)
    env.update(
        PATH=str(Path(env["SystemRoot"]) / "System32"),
        HTTP_PROXY="http://127.0.0.1:9", HTTPS_PROXY="http://127.0.0.1:9",
        WEBVIEW2_USER_DATA_FOLDER=str(web),
        WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=(
            "--disable-background-networking --disable-backgrounding-occluded-windows "
            "--disable-renderer-backgrounding --disable-background-timer-throttling "
            "--disable-features=CalculateNativeWinOcclusion --disable-gpu "
            "--proxy-server=http://127.0.0.1:9 --proxy-bypass-list=labrelay.localhost"
        ),
    )
    if phase==2: env["JOURNEY_RESUME"]="1"
    if phase==3: env["JOURNEY_POSTPONE"]="1"
    if pilot:env.update(pilot)
    block = c.create_unicode_buffer("".join(f"{k}={v}\0" for k, v in sorted(
        env.items(), key=lambda pair: pair[0].upper())) + "\0")
    start = win.StartInfo()
    start.cb = c.sizeof(start)
    start.desktop = desktop
    info = win.ProcessInfo()
    line = c.create_unicode_buffer(f'"{copy}"')
    win.checked(win.create(str(copy), line, None, None, False, 0x400, block, str(home),
                           c.byref(start), c.byref(info)))
    win.close(info.thread)
    return info


def entries(path):
    return path.read_text(encoding="utf8").splitlines() if path.exists() else []


def exercise(desktop, name, exe, home, phase, pilot=None):
    events = home / "events"
    before = len(entries(events))
    proc = launch(exe, home, name, phase, pilot)
    try:
        probe = win.Probe(desktop, proc)
        timeout = time.monotonic() + (300 if pilot else 65)
        while True:
            history = entries(events)
            for entry in history[before:]:
                print("UI",entry,flush=True)
                win.require(entry.isascii() and entry.replace("-","").isalnum() and not entry.startswith("failure"), "Unexpected step " + entry)
                if entry=="quickdelivery" and (home/"ready-for-test").is_file():
                    (home/"execute-qa").touch()
                if entry == "pass":
                    probe.button(win.CLOSE)
                    win.require(win.wait_process(proc.process,6000)==0, "Window did not close")
                    return
                time.sleep(0.12)
                probe.owned(probe.parent)
                win.capture(probe.parent).save(ROOT / "build" / f"journey-{entry}.png")
            before = len(history)
            win.require(time.monotonic()<timeout, "UI timeout")
            time.sleep(0.06)
    except Exception:
        if win.wait_process(proc.process,0) == 258 and "probe" in locals():
            probe.owned(probe.parent)
            win.capture(probe.parent).save(ROOT / "build" / "journey-failure.png")
        print("Last fixture events",entries(home/"trace")[-12:])
        raise
    finally:
        if win.wait_process(proc.process, 0) == 258:
            win.terminate(proc.process, 1)
            win.wait_process(proc.process, 3000)
        win.close(proc.process)
        time.sleep(0.5)


def run(desktop, name, exe, home):
    win.checked(win.set_desk(desktop))
    win.checked(win.permonitor(-4))
    path = home / "LOCALAPPDATA/LabRelay/tasks/last.json"
    for phase, status in [(1,"cancelled"), (2,"completed")]:
        exercise(desktop, name, exe, home, phase)
        raw = path.read_text(encoding="utf8")
        task = json.loads(raw)
        win.require(task["status"] == status and task["id"] == INSTANCE, "Unexpected checkpoint")
        win.require("请你自己完成" not in raw and "ou_fixture" not in raw, "Private data persisted")
    logged = entries(home/"trace")
    win.require(logged.count("cwd:instance")==2 and logged.count("native:approval")==1, "Missing native approval or wrong cwd")
    for key in ("answer:free-text-received","prompt:previous","prompt:ready","dialog:setup",
                "docker:feishu","dialog:access","ui:show_report","ui:complete_task","ui:confirm_delivery","native:steer","knowledge:two-reviews"):
        win.require(key in logged, f"Missing fixture event {key}")
    print("PASS: real WebView, native protocol bridge, prompt, checkpoint and approvals; simulated agent, Docker and Feishu")


def main():
    if len(sys.argv) != 1:
        raise SystemExit("Only the isolated test build is allowed. Do not pass a release executable.")
    with win.disposable_desktop(prefix="labrelay-journey-") as temp:
        home = Path(temp)
        exe = build(home)
        name = "LabRelayJourney-" + uuid.uuid4().hex
        desktop = win.checked(win.create_desk(name, None, None, 0, 0x8F, None))
        try:
            with ThreadPoolExecutor(max_workers=1) as worker:
                worker.submit(run, desktop, name, exe, home).result(timeout=160)
        finally:
            win.close_desk(desktop)
            time.sleep(0.8)


if __name__ == "__main__":
    main()
