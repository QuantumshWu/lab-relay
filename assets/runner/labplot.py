"""Small plotting helpers for LabTwin. Plain matplotlib.pyplot also inherits the theme."""
from pathlib import Path
import json

_style=Path(__file__).with_name("labtwin.mplstyle")
theme=json.loads(Path(__file__).with_name("zlc-plot.json").read_text("utf8"))
cycle=tuple(theme["cycle"])
pulses=tuple(theme["pulses"])
brackets=tuple(theme["brackets"])

def prepare(figure):
    """Matplotlib 3.10 handles font lists for text, but not MathText runs."""
    from matplotlib import font_manager as fm
    from matplotlib import mathtext
    mapping=getattr(mathtext.MathTextParser,"_font_type_mapping",{})
    custom=mapping.get("custom")
    if custom is None or getattr(custom,"_labtwin",False):return
    path=Path("/usr/local/share/fonts/labtwin/Helvetica-Light.ttf")
    if path.is_file() and not any(f.name=="Helvetica Light" for f in fm.fontManager.ttflist):
        fm.fontManager.addfont(path)
    cjk=fm.findfont("Noto Sans SC")
    class MixedFonts(custom):
        _labtwin=True
        def _get_glyph(self,fontname,font_class,sym):
            if len(sym)==1 and ord(sym)>127:
                font=self._get_font(fontname)
                if font is not None and not font.get_char_index(ord(sym)):
                    fallback=fm.get_font(cjk)
                    if fallback.get_char_index(ord(sym)):return fallback,ord(sym),False
            return super()._get_glyph(fontname,font_class,sym)
    mapping["custom"]=MixedFonts

def context(overrides=None):
    """Local ZLC defaults with optional per-figure Matplotlib rc overrides."""
    import matplotlib as mpl
    return mpl.rc_context(rc=overrides or {},fname=_style)

def curve(ax,x,y,*,series=0,**kwargs):
    """Plot a numbered curve. Explicit Matplotlib keywords always win."""
    options={"color":cycle[series%len(cycle)],"alpha":theme["alpha"]}
    return ax.plot(x,y,**(options|kwargs))

def fit(ax,x,y,**kwargs):
    color,width,opacity=theme["fit"]
    return ax.plot(x,y,**({"color":color,"linewidth":width,"alpha":opacity}|kwargs))

def uncertainty(ax,x,y,yerr,**kwargs):
    opacity,width,cap=theme["uncertainty"]
    return ax.errorbar(x,y,yerr=yerr,**({"capsize":cap,"elinewidth":width,"alpha":opacity,"fmt":"none"}|kwargs))

def threshold(ax,value,*,vertical=True,**kwargs):
    color,width,opacity=theme["threshold"]
    return (ax.axvline if vertical else ax.axhline)(value,**({"color":color,"linewidth":width,"alpha":opacity}|kwargs))
