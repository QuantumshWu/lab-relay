"""Regenerate portable drawing defaults directly from ZLC's Rust plot library.

Only the release maintainer needs the original project and rustc. The runtime
build uses the checked-in, content-addressed export and no local toolchain.
"""
import argparse
import copy
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
THEME = ROOT/"assets/runner/zlc-plot.json"

def font(root):
    """Rebuild the legacy Type 1 converter's malformed sfnt tables for xdvipdfmx.
    Keep names, copyright, all encoded outlines, bearings, widths and kern pairs.
    fontTools is needed only when regenerating the checked-in export.
    """
    from fontTools.ttLib import TTFont
    from fontTools.fontBuilder import FontBuilder
    source=root/"crates/zlc-plot/fonts/helvetica-light-587ebe5a59211.ttf"
    if hashlib.sha256(source.read_bytes()).hexdigest()!="8d8b2f230f9949e136bb787117197b08798316a7155ccbcc8ddca8e0238c4e3d":
        raise ValueError("Review the new typeface and distribution rights first")
    f=TTFont(source,recalcTimestamp=False)
    lut={g:(".notdef" if i==0 else "g%04d"%i) for i,g in enumerate(f.getGlyphOrder())}
    glyphs={}
    for name,key in lut.items():
        val=copy.deepcopy(f["glyf"][name])
        val.removeHinting()
        for part in getattr(val,"components",[]):part.glyphName=lut[part.glyphName]
        glyphs[key]=val
    fb=FontBuilder(f["head"].unitsPerEm,isTTF=True)
    fb.font.recalcTimestamp=False
    fb.font["head"].created=fb.font["head"].modified=3820000000
    fb.setupGlyphOrder(list(lut.values()))
    fb.setupCharacterMap({i:lut[g] for i,g in f.getBestCmap().items()})
    fb.setupGlyf(glyphs)
    fb.setupHorizontalMetrics({lut[g]:pair for g,pair in f["hmtx"].metrics.items()})
    fb.setupHorizontalHeader(ascent=f["hhea"].ascent,descent=f["hhea"].descent,lineGap=f["hhea"].lineGap)
    fb.font["name"]=f["name"]
    fb.font["kern"]=copy.deepcopy(f["kern"])
    for table in fb.font["kern"].kernTables:
        table.kernTable={(lut[left],lut[right]):v for (left,right),v in table.kernTable.items()}
    fb.setupOS2(**{key:getattr(f["OS/2"],key) for key in (
        "sTypoAscender","sTypoDescender","sTypoLineGap","usWinAscent","usWinDescent","fsType","usWeightClass")})
    fb.setupPost()
    with tempfile.TemporaryDirectory(prefix="labtwin-font-") as work:
        path=Path(work)/"Helvetica-Light.ttf"
        fb.save(path)
        v=TTFont(path)
        assert set(f.getBestCmap())==set(v.getBestCmap())
        for code,g in f.getBestCmap().items():
            key=v.getBestCmap()[code]
            assert f["hmtx"][g]==v["hmtx"][key]
            assert f["glyf"][g].getCoordinates(f["glyf"])==v["glyf"][key].getCoordinates(v["glyf"])
        print("Checked",len(v.getBestCmap()),"code points.",hashlib.sha256(path.read_bytes()).hexdigest())
        shutil.copyfile(path,THEME.with_name(path.name))

def export(root, rustc):
    module = root/"crates/zlc-plot/src/style.rs"
    compiler = Path(rustc or shutil.which("rustc") or
                    root/".tools/rust-1.99.1-x86_64-pc-windows-gnu/bin/rustc.exe").resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix="labtwin-style-") as temp:
        work = Path(temp)
        shutil.copyfile(module,work/"style.rs")
        shutil.copyfile(ROOT/"tools/export_plot.rs",work/"export_plot.rs")
        exe = work/("export_plot.exe" if os.name=="nt" else "export_plot")
        env = dict(os.environ)
        env["PATH"]=str(compiler.parent)+os.pathsep+env["PATH"]
        subprocess.run([compiler,"--edition=2024","export_plot.rs","-o",exe],cwd=work,env=env,check=True)
        data = json.loads(subprocess.check_output([exe],cwd=work,env=env))
    data["module_sha256"] = hashlib.sha256(module.read_bytes().replace(b"\r\n",b"\n")).hexdigest()
    THEME.write_text(json.dumps(data,ensure_ascii=False,indent=2,sort_keys=True)+"\n",encoding="utf8",newline="\n")
    print("Resolved",len(data["rc"]),"ZLC defaults and",len(data["cycle"]),"series inks.")

def matplotlibrc(data):
    rc = dict(data["rc"])
    # The product positions its own axes. For standalone figures let
    # Matplotlib measure the labels, margins and multi-panel geometry.
    rc = {k:v for k,v in rc.items() if not k.startswith("figure.subplot.")}
    faces = [rc["font.family"][0],"Noto Sans SC","DejaVu Sans"]
    colors = [x.lstrip("#") for x in data["cycle"]]
    rc.update({"font.family":faces,"font.sans-serif":faces,
               "mathtext.rm":faces[0],"mathtext.sf":faces[0],"mathtext.it":faces[-1]+":italic",
               "mathtext.cal":faces[-1]+":italic","figure.hooks":"labplot:prepare",
               "axes.prop_cycle":"cycler('color', "+repr(colors)+")",
               "figure.constrained_layout.use":True,"figure.figsize":[3.65,2.35],
               "figure.dpi":150,"savefig.dpi":360,"savefig.bbox":"tight","savefig.pad_inches":0.055,
               "axes.unicode_minus":True,"pdf.fonttype":42,"ps.fonttype":42})
    def fmt(v):
        return ", ".join(str(x) for x in v) if isinstance(v,list) else str(v)
    return "".join(f"{k} : {fmt(v)}\n" for k,v in sorted(rc.items())).encode()

def pgfplots(data):
    rc = data["rc"]
    colors = [f"LTcurve{n}" for n in range(len(data["cycle"]))]
    palette = "".join("\\definecolor{%s}{HTML}{%s}\n"%(name,value[1:]) for name,value in zip(colors,data["cycle"]))
    cycle = "".join("color=%s,solid,no marks\\\\\n"%c for c in colors)
    return (palette+r"""\IfFontExistsTF{Helvetica Light}{\newfontfamily\labplotface{Helvetica Light}}{\let\labplotface\sffamily}
\newcommand{\labtwinplots}{%
  \pgfplotscreateplotcyclelist{labtwin}{
"""+cycle+r"""}
  \pgfplotsset{every axis/.append style={
    cycle list name=labtwin,axis line style={line width=%spt},
    tick align=inside,major tick length=%spt,tick style={line width=%spt},
    legend style={draw=none,fill=none,font=\footnotesize\labplotface},
    tick label style={font=\footnotesize\labplotface},label style={font=\small\labplotface}},
    every axis plot/.append style={line width=%spt}}}
\@ifpackageloaded{pgfplots}{\labtwinplots}{\AddToHook{package/pgfplots/after}{\labtwinplots}}
"""%(rc["axes.linewidth"],rc["xtick.major.size"],rc["xtick.major.width"],rc["lines.linewidth"])).encode()

if __name__=="__main__":
    cli=argparse.ArgumentParser(description=__doc__)
    cli.add_argument("zlc",type=Path,nargs="?",default=ROOT.parent/"Zou_lab_control_v3")
    cli.add_argument("--rustc")
    args=cli.parse_args()
    export(args.zlc,args.rustc)
    font(args.zlc)
