"""Windows private desktop. The actual ComboBox handlers, MSIX Codex catalog
and desktop-bundled Claude Code executable talk only to a loopback fixture."""
import http.server,os,secrets,shutil,threading,uuid
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import journey,window_probe as win
from local_claude import ClaudeFixture
from local_codex import test_profile

def exercise(desk,name,exe,home,env):
    win.checked(win.set_desk(desk))
    win.checked(win.permonitor(-4))
    journey.exercise(desk,name,exe,home,1,pilot=env)

def main():
    cli=Path(os.environ["LABRELAY_CLAUDE_TEST"]).resolve()
    assert cli.is_file() and cli.name.lower()=="claude.exe"
    with test_profile() as profile,http.server.ThreadingHTTPServer(("127.0.0.1",0),ClaudeFixture) as server:
        home=Path(profile)
        exe=journey.build(home,pilot="chooser")
        bundle=home/"LOCALAPPDATA/Claude-Data/claude_pzs8sxrjxfjjc/claude-code/2.1.352/0123456789ab"
        bundle.mkdir(parents=True)
        shutil.copyfile(cli,bundle/"claude.exe")
        server.task=home/"LOCALAPPDATA/LabTwin/dialog/connection-test"
        server.task.mkdir(parents=True)
        server.expected=secrets.token_hex(20)
        (server.task/"native-proof.txt").write_text(server.expected)
        server.turn=0
        server.lock=threading.Lock()
        server.command_ok=server.received=False
        base=f"http://127.0.0.1:{server.server_port}"
        env=dict(ANTHROPIC_API_KEY="test-only",ANTHROPIC_BASE_URL=base,DISABLE_AUTOUPDATER="1",
                 CLAUDE_CODE_GIT_BASH_PATH=str(Path(os.environ["ProgramFiles"])/"Git/bin/bash.exe"),
                 CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC="1",NO_PROXY="127.0.0.1,localhost",ALL_PROXY=base)
        name="LabTwinChooser-"+uuid.uuid4().hex
        desk=win.checked(win.create_desk(name,None,None,0,0x8F,None))
        threading.Thread(target=server.serve_forever,daemon=True).start()
        try:
            with ThreadPoolExecutor(max_workers=1) as pool:
                pool.submit(exercise,desk,name,exe,home,env).result(timeout=140)
            assert server.command_ok and server.received
            print("PASS: actual dropdowns and Claude Code Auto on a private desktop")
        finally:
            server.shutdown()
            win.close_desk(desk)
if __name__=="__main__":main()
