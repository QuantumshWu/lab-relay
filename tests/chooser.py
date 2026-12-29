"""Windows private desktop. The actual ComboBox handlers, MSIX Codex catalog
and desktop-bundled Claude Code executable talk only to a loopback fixture."""
import os,shutil,uuid
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import journey,window_probe as win
from scripted import Model
from local_codex import test_profile

def exercise(desk,name,exe,home,env):
    win.checked(win.set_desk(desk))
    win.checked(win.permonitor(-4))
    journey.exercise(desk,name,exe,home,1,pilot=env)

def main():
    cli=Path(os.environ["LABRELAY_CLAUDE_TEST"]).resolve()
    assert cli.is_file() and cli.name.lower()=="claude.exe"
    with test_profile() as profile,Model() as model:
        home=Path(profile)
        exe=journey.build(home,pilot="chooser")
        bundle=home/"LOCALAPPDATA/Claude-Data/claude_pzs8sxrjxfjjc/claude-code/2.1.352/0123456789ab"
        bundle.mkdir(parents=True)
        shutil.copyfile(cli,bundle/"claude.exe")
        env=dict(model.env(),CLAUDE_CODE_GIT_BASH_PATH=str(Path(os.environ["ProgramFiles"])/"Git/bin/bash.exe"))
        name="LabTwinChooser-"+uuid.uuid4().hex
        desk=win.checked(win.create_desk(name,None,None,0,0x8F,None))
        try:
            with ThreadPoolExecutor(max_workers=1) as pool:
                pool.submit(exercise,desk,name,exe,home,env).result(timeout=140)
            assert [a["by"] for a in model.asked]==["claude"]
            print("PASS: actual dropdowns and the connection of Claude Code on a private desktop")
        finally:win.close_desk(desk)
if __name__=="__main__":main()
