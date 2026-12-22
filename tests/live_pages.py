"""Formulas and PDF pages as pictures in the released image, with the limits of a real job and without a network.

python -B tests/live_pages.py   needs Docker and the released image; a few seconds.
"""
import json
import os
from pathlib import Path
import subprocess
import sys

FORMULAS=[r"P_e=\frac{\Omega^2}{\Omega^2+\Delta^2}\sin^2\!\left(\frac{\sqrt{\Omega^2+\Delta^2}\,t}{2}\right)",
    r"H=\frac{\hbar}{2}\begin{pmatrix}0&\Omega\\\Omega^*&-2\Delta\end{pmatrix}",
    "\\begin{align}\n\\dot c_g&=-\\frac{i\\Omega}{2}c_e\\label{a}\\\\\n\n\\dot c_e&=i\\Delta c_e-\\frac{i\\Omega}{2}c_g \\tag{2}\n\\end{align}",
    r"\eta=k\sqrt{\frac{\hbar}{2m\omega}},\quad \text{失谐 }\Delta=2\pi\times 88\,\text{kHz}",
    r"\rho=\begin{bmatrix}\rho_{gg}&\rho_{ge}\\\rho_{eg}&\rho_{ee}\end{bmatrix},\qquad \begin{cases}1&t<0\\0&t\ge 0\end{cases}",
    "+".join(rf"\frac{{\hbar\omega_{{{n}}}}}{{{n}}}" for n in range(1,40))]
WRONG=r"\notacommand{x}"


def order(**what):
    r=subprocess.run([sys.executable,"-IB","/policy/attachments.py",json.dumps(what)],capture_output=True,text=True,timeout=80)
    line=next((l for l in r.stdout.splitlines() if l.startswith("LABTWIN_READ")),None)
    assert line,r.stderr[-800:]
    return json.loads(Path(json.loads(line[13:])["result"]).read_text("utf8"))


def inside():
    from PIL import Image,ImageDraw
    import pypdf
    os.chdir("/workspace")
    ink=lambda file:Image.open(file).convert("L").point(lambda v:255 if v<128 else 0).getbbox()
    for wanted in (FORMULAS,[*FORMULAS,WRONG]):  # One that LaTeX refuses does not take the others with it.
        out=order(formulas=wanted)
        assert set(out)==set(FORMULAS),[f[:40] for f in FORMULAS if f not in out]
        for file in out.values():
            w,h=Image.open(file).size;a,b,c,d=ink(file)
            assert w>1100 and min(a,b,w-c,h-d)>2,(file,w,h,(a,b,c,d))  # Nothing is cut off.
    print("PASS: matrices, aligned lines, cases, Chinese words and a long sum are whole; a wrong formula is left out alone")
    # Every page has its number and its corners drawn, so that a page that is cut off or shown with its neighbour is noticed.
    sizes=[(960,540),(595,842),(1684,1190),(595,9000)];pages=[]
    for w,h in sizes:
        im=Image.new("RGB",(w,h),"white");d=ImageDraw.Draw(im)
        for x,y in ((6,6),(w-26,6),(6,h-26),(w-26,h-26)):d.rectangle((x,y,x+20,y+20),fill="black")
        pages.append(im)
    pages[0].save("mixed.pdf",save_all=True,append_images=pages[1:],resolution=72)
    book=pypdf.PdfWriter(clone_from="mixed.pdf");book.pages[1].rotate(90);book.write("mixed.pdf")
    rows=order(files=["mixed.pdf"],pages="1-4")["mixed.pdf"]
    assert [r["title"] for r in rows["media"]]==[f"第 {n} 页" for n in range(1,5)],rows
    for r,(w,h) in zip(rows["media"],[sizes[0],sizes[1][::-1],*sizes[2:]]):
        im=Image.open(r["file"]).convert("L")
        assert abs(im.width/im.height/(w/h)-1)<.03,(r["title"],im.size)
        assert im.getpixel((int(16/w*im.width),int(16/h*im.height)))<90
        assert im.getpixel((im.width-int(16/w*im.width),im.height-int(16/h*im.height)))<90,r["title"]
    assert Image.open(rows["media"][3]["file"]).width>600  # A very long page can still be read.
    print("PASS: slides, a turned page, a large page and a very long one, each alone and whole")


if __name__=="__main__":
    if sys.argv[1:]==["inside"]:inside()
    else:
        ROOT=Path(__file__).resolve().parents[1]
        image=next(l.split("image:")[1].strip().strip('"') for l in (ROOT/"assets/runtime/compose.yaml").read_text("utf8").splitlines() if "labrelay-hermes-feishu" in l)
        raise SystemExit(subprocess.run(["docker","run","--rm","--network","none","--cpus","2","--memory","2g","--pids-limit","256","-u","0","-w","/workspace","--tmpfs","/workspace",
            "-v",f"{ROOT/'assets/runtime/policy'}:/policy:ro","-v",f"{ROOT/'assets/runtime/policy/pypdfium2.whl'}:/opt/labtwin/pypdfium2.whl:ro","-v",f"{Path(__file__).resolve()}:/live_pages.py:ro",
            "--entrypoint","/opt/hermes/.venv/bin/python",image,"-B","-u","/live_pages.py","inside"],timeout=100).returncode)
