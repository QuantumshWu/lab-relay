"""What an answer needs besides its words: its formulas as pictures, and all of a long one as a PDF.

LaTeX runs in a container of its own without a network and without any file of a person (Program.compile). So a source can hold
whatever a model has written.
"""
import asyncio
import re
import unicodedata
import cards
from desks import Refusal

# The notation of physics, as people and models write it, also with signs such as μ, ≤ and ². A sign that the letters of a text do
# not have comes from another font, and one that no font has is left out.
SIGNS=r"""\usepackage{cancel,siunitx,mhchem,physics,braket}
\let\div\divisionsymbol
\makeatletter
\let\onebraket\braket
\def\braket#1{\@ifnextchar\bgroup{\twobraket{#1}}{\onebraket{#1}}}
\def\twobraket#1#2{\left\langle#1\middle|#2\right\rangle}
\makeatother
\usepackage[mathrm=sym,mathbf=sym]{unicode-math}
% In braces, so that they can stand behind _ and ^ as they always could.
\def\as#1#2{\def#1##1{{#2{##1}}}}
\AtBeginDocument{\as\mathrm\symrm\as\mathbf\symbf\as\bm\symbfit\as\boldsymbol\symbfit\as\mathcal\symcal\as\mathscr\symscr\as\mathbb\symbb\as\mathfrak\symfrak}
\xeCJKsetup{CJKmath=true}
\newfontfamily\more{Noto Serif CJK SC}\newfontfamily\most{DejaVu Sans}
\DeclareRobustCommand\sign[1]{\iffontchar\font"#1 \char"#1 \else{\more\iffontchar\font"#1 \char"#1 \else\most\iffontchar\font"#1 \char"#1 \fi\fi}\fi}
"""
TEX=r"""\documentclass[multi=page,border=6pt]{standalone}
\usepackage{amsmath,amssymb,mathtools,xcolor,xeCJK}
\setCJKmainfont{Noto Sans CJK SC}
"""+SIGNS+r"""\newsavebox{\formula}
\begin{document}
"""
# A display environment becomes the form that may stand inside.
INNER={"align":"aligned","flalign":"aligned","eqnarray":"aligned","split":"aligned","alignat":"alignedat","gather":"gathered","multline":"gathered","equation":"","displaymath":"","math":""}
# The notes template of the lab.
PAPER=r"""\documentclass[11pt]{article}
\usepackage[short]{labtwin}
\usepackage{array,longtable,fvextra}
"""+SIGNS+r"""\setmonofont{Noto Sans Mono CJK SC}
\pdfstringdefDisableCommands{\def\sign#1{}}
\setcounter{secnumdepth}{0}
\begin{document}
"""
ESCAPES={"\\":r"\textbackslash{}","~":r"\textasciitilde{}","^":r"\textasciicircum{}",**{c:"\\"+c for c in "{}$&#_%"}}
SIGN=re.compile("[^\0-\x7f\u2010-\u2027\u2e80-\u9fff\ue000-\ufaff\ufe30-\ufe4f\uff00-\uffef\U00020000-\U0003ffff]")  # Neither ASCII nor Chinese.
UNSEEN=re.compile("[\u200b-\u200f\u2060\ufe00-\ufe0f\ufeff]")
OTHERS=str.maketrans({"µ":"μ","ħ":"ℏ","Å":"\u212b","½":r"\tfrac12 ","√":r"{\mathop{√}}","’":"'"})  # The letters of a formula have them under another number.
MATH=re.compile(r"(?<![\\$])\$(?=[^\s$])([^$\n]*?[^\s$\\])\$(?!\d)|\\\((.+?)\\\)")  # Pandoc's rule, so that a price does not open a formula.
SLOT=re.compile("\ue000(\\d+)\ue001")
LEVELS={"h1":"section","h2":"subsection","h3":"subsubsection"}


def inside(expr):
    """A formula in the form that may stand inside a line."""
    expr="".join(written(x) if n%2 else x.translate(OTHERS) for n,x in enumerate(re.split(r"(\\(?:text|mbox)\{[^{}]*\})",expr)))
    expr=re.sub(r"\\(begin|end)\{("+"|".join(INNER)+r")\*?\}",lambda m:"\\"+m[1]+"{"+INNER[m[2]]+"}" if INNER[m[2]] else "",expr)
    expr=re.sub(r"\\tag\*?\{([^{}]*)\}",r"\\qquad(\\text{\1})",re.sub(r"\\(?:label\{[^{}]*\}|nonumber|notag)","",expr))
    return re.sub(r"\n\s*\n+","\n",expr.strip())  # TeX allows no empty line here.


def formula(expr):
    expr=inside(expr)
    return ("\\begin{page}\\sbox{\\formula}{$\\displaystyle "+expr+"$}\\ifdim\\wd\\formula<360pt\\makebox[360pt]{\\usebox{\\formula}}"
            "\\else\\usebox{\\formula}\\fi\\end{page}\n")


def drawn(pdf):
    """The pages as pictures, sharp on a phone."""
    import io
    import pypdfium2
    out=[]
    with pypdfium2.PdfDocument(pdf) as book:
        for page in book:
            w,h=page.get_size()
            buf=io.BytesIO()
            page.render(scale=min(3.15,3000/w,2100/h)).to_pil().convert("RGB").save(buf,"PNG")
            out.append(buf.getvalue())
    return out


def written(text):return SIGN.sub(lambda m:f"\\sign{{{ord(m[0]):X}}}",UNSEEN.sub("",text))


def escaped(text):return written("".join(ESCAPES.get(c,c) for c in unicodedata.normalize("NFC",text)))


def wide(text):
    """In letters. A Chinese one takes the room of two."""
    return sum(2 if unicodedata.east_asian_width(c) in "WF" else 1 for c in SLOT.sub("formula",text))


class Document:
    """The Markdown of an answer as LaTeX."""
    def __init__(self,text):
        self.parts=[]  # What is LaTeX already.
        def slot(m):
            if m[3] or m[4]:part="$"+inside((m[3] or m[4]).strip())+"$"
            elif m[6] is not None:part=r"\textit{["+escaped(m[5] or "图片")+"]}"
            else:return m[0]
            self.parts.append(part)
            return f"\ue000{len(self.parts)-1}\ue001"
        from markdown_it.tree import SyntaxTreeNode
        text=re.sub("[\ue000-\ue002]","",text.replace("\r\n","\n"))
        out,at=[],0
        for m in cards.PARTS.finditer(text):  # Whatever stands in code stays as it is.
            out+=[self.math(text[at:m.start()]),slot(m)]
            at=m.end()
        self.source=PAPER+"".join(self.block(n) for n in SyntaxTreeNode(cards.parser().parse("".join(out)+self.math(text[at:]))).children)+r"\end{document}"

    def math(self,text):
        def slot(m):
            self.parts.append("$"+inside(m[1] or m[2])+"$")
            return f"\ue000{len(self.parts)-1}\ue001"
        return MATH.sub(slot,text)

    def words(self,text):return SLOT.sub(lambda m:self.parts[int(m[1])],escaped(text))

    def inline(self,text):
        out=[]
        for t in cards.parser().parseInline(cards.mended(text))[0].children or []:
            if t.type=="text":out.append(self.words(t.content))
            elif t.type=="softbreak":out.append("\n")
            elif t.type=="hardbreak":out.append("\\\\\n")
            elif t.type=="code_inline":out.append(r"\texttt{"+self.words(t.content)+"}")
            elif t.type=="link_open":out.append(r"\href{"+re.sub(r"([%#&{}\\])",r"\\\1",str(t.attrs.get("href") or ""))+"}{")
            elif t.type in ("strong_open","em_open"):out.append(r"\textbf{" if t.type[0]=="s" else r"\emph{")
            elif t.type in ("strong_close","em_close","link_close"):out.append("}")
            elif t.type=="image":out.append(self.words("["+(t.content or "图片")+"]"))
        return "".join(out)

    def inner(self,node):return "".join(self.block(n) for n in node.children)

    def block(self,node):
        kind,text=node.type,(node.children[0].content if node.children and node.children[0].type=="inline" else "")
        if kind=="heading":return f"\\{LEVELS.get(node.tag,'paragraph')}{{{self.inline(text)}}}\n\n"
        if kind=="paragraph":
            alone=SLOT.fullmatch(text.strip())
            return ("\\["+self.parts[int(alone[1])][1:-1]+"\\]" if alone and self.parts[int(alone[1])][0]=="$" else self.inline(text))+"\n\n"
        if kind in ("bullet_list","ordered_list"):
            name="itemize" if kind[0]=="b" else "enumerate"
            first="" if kind[0]=="b" or node.attrs.get("start",1)==1 else f"\\setcounter{{enumi}}{{{int(node.attrs['start'])-1}}}\n"
            return f"\\begin{{{name}}}\n{first}"+"".join("\\item "+self.inner(i) for i in node.children)+f"\\end{{{name}}}\n\n"
        if kind=="blockquote":return "\\begin{quote}\n"+self.inner(node)+"\\end{quote}\n\n"
        if kind in ("fence","code_block"):
            code=written(re.sub(r"[\\{}]",lambda m:ESCAPES[m[0]],node.content.rstrip("\n")))
            return "\\begin{Verbatim}[commandchars=\\\\\\{\\},breaklines=true,breakanywhere=true,fontsize=\\small]\n"+code+"\n\\end{Verbatim}\n\n"
        if kind=="hr":return "\\medskip\\hrule\\medskip\n\n"
        if kind!="table":return self.words(node.content or "")+"\n\n"
        rows=[[re.sub(r"(?i)<br\s*/?>","\n",c.children[0].content if c.children else "") for c in row.children] for part in node.children for row in part.children]
        # Every column gets the room that its longest cell needs. A line holds about 75 letters.
        long=[min(36,6+max(wide(line) for cell in column for line in cell.split("\n"))) for column in zip(*rows)]
        width="".join(f">{{\\raggedright\\arraybackslash}}p{{\\dimexpr {n/sum(long):.4f}\\linewidth-2\\tabcolsep\\relax}}" for n in long)
        line=lambda row,form="{}":" & ".join(form.format(self.inline(c).replace("\n","\\newline ")) for c in row)+" \\\\\n"
        return "\\begin{longtable}{"+width+"}\n\\toprule\n"+line(rows[0],"\\textbf{{{}}}")+"\\midrule\\endhead\n"+"".join(map(line,rows[1:]))+"\\bottomrule\n\\end{longtable}\n\n"


class Paper:
    def __init__(self,program):self.program=program

    async def formulas(self,wanted):
        """A picture of each, all in one go. One that LaTeX refuses is left out."""
        try:pdf=await self.program.compile(TEX+"".join(map(formula,wanted))+r"\end{document}")
        except Refusal:
            if len(wanted)==1:return {}
            half=len(wanted)//2
            one,two=await asyncio.gather(self.formulas(wanted[:half]),self.formulas(wanted[half:]))
            return one|two
        return dict(zip(wanted,await asyncio.to_thread(drawn,pdf)))

    async def pdf(self,text):return await self.program.compile(Document(text).source)
