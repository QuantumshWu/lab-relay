"""The Markdown of an answer as Feishu cards.

An answer is read by the CommonMark rules and written again in the form Feishu's cards know. So there is one rule for
everything a model can write: what is formatting there is formatting here, and every other character stands for itself.
What is no text in a card gets a component of its own: a table is a table, a formula is a picture, and so is a picture of the
folder where the answer shows it.
"""
import html
import json
import re
import unicodedata
import urllib.parse

LIMIT=22_000  # Bytes of one card. Feishu allows 30 KB.
TABLES=5  # In one card.
MOST=6  # Cards for one answer. The rest goes out as a file.
OPENED="labtwin_writing"  # The name of the element that says what a LabTwin is at. A card that has one is not finished.
NOTES="labtwin_notes"  # That of what there is to know besides, above it.
ENDED="labtwin_ended"  # That of the line below a finished card: how it has ended, and when.
LIGHTS={"🟢":"green","🟠":"orange","🔴":"red","⚪":"grey"}  # How things stand, to be seen at a glance: such a line begins with one of them and has its colour.
# Code, display formulas, pictures. Whatever stands in code is only code.
PARTS=re.compile(r"(?s)(`{3,}|~{3,}).*?(?:\1|\Z)|(`+)(?!`).*?(?<!`)\2(?!`)|(?<!\\)\$\$(.+?)(?<!\\)\$\$|\\\[(.+?)\\\]"
                 r"|!\[([^\]\n]*)\]\(\s*(<[^>\n]*>|(?:[^()\n]|\([^()\n]*\))*?)(?:\s+\"[^\"\n]*\")?\s*\)")
OPEN=re.compile(r"(?s)(?<!\\)(?:\$\$|\\\[)(?:(?!\n\s*\n).)*\Z")
SLOT=re.compile("\ue000(\\d+)\ue001")
LINK=re.compile(r"https?://[^\s<>\"'`，。；、）》】”’]+")
SPECIAL={c:f"&#{ord(c)};" for c in "\\`*_~<>[]"}
START=re.compile(r"(?m)^([ \t]*)(#{1,6}(?=\s|$)|[-+=](?=[\s=-]|$)|\d{1,9}[.)](?=\s|$)|\|)")
PARSER=None


def parser():
    global PARSER
    if PARSER is None:
        from markdown_it import MarkdownIt
        PARSER=MarkdownIt("commonmark",{"html":False,"maxNesting":60}).enable(["table","strikethrough"])
    return PARSER


def formulas(text):
    """The display formulas of a text, each once."""
    return list(dict.fromkeys(found for m in PARTS.finditer(text) if (found:=(m[3] or m[4] or "").strip())))


def local(source):
    """The file of the folder that a picture in a text means, or nothing if it is one of the web."""
    source=urllib.parse.unquote((source or "").strip().strip("<>")).removeprefix("file://")
    return "" if re.match(r"[a-zA-Z][\w+.-]+:",source) else source


def pictures(text):
    """The files that a text shows, each once."""
    return list(dict.fromkeys(found for m in PARTS.finditer(text) if (found:=local(m[6]))))


def space(c):return not c or c.isspace()
def mark(c):return unicodedata.category(c)[0] in "PS"


def mended(text):
    """Chinese has no space around a bold word. CommonMark needs one between a letter and the sign if a bracket or a stop
    stands on the other side of it, and so does Feishu."""
    out="";open_=False
    for part in re.split(r"(?s)(`+(?!`).*?(?<!`)`+|(?<![\\*])\*\*(?!\*))",text):
        out+=part
        if part=="**":out+="\ue002"
    pieces=out.split("**\ue002");out=pieces[0]
    for after in pieces[1:]:
        a,b=out[-1:],after[:1]
        if not open_ and not space(b):
            if mark(b) and a and not space(a) and not mark(a):out+=" "
            out+="**";open_=True
        elif open_:
            out+="**";open_=False
            if a and mark(a) and b and not space(b) and not mark(b):out+=" "
        else:out+="**"
        out+=after
    return out


def quoted(text):
    """Letters that mean themselves."""
    text=re.sub(r"&(?=#?\w+;)","&#38;",text)
    return "".join(SPECIAL.get(c,c) for c in text)


def words(text):
    """A bare address stays one that can be clicked."""
    out="";at=0
    for m in LINK.finditer(text):
        out+=quoted(text[at:m.start()])+f"[{quoted(m[0])}]({address(m[0])})"
        at=m.end()
    return out+quoted(text[at:])


def address(url):
    return url.replace("(","%28").replace(")","%29").replace(" ","%20").replace("<","%3C").replace(">","%3E")


def inline(text):
    """The words of one paragraph."""
    out=[];links=[]
    for t in (parser().parseInline(mended(text))[0].children or []):
        if t.type=="text":out.append(t.content if links and links[-1] else None);out[-1]=quoted(t.content) if links else words(t.content)
        elif t.type in ("softbreak","hardbreak"):out.append("\n")
        elif t.type=="code_inline":
            run="`"*(1+max(map(len,re.findall(r"`+",t.content)),default=0));pad=" " if "`" in (t.content[:1]+t.content[-1:]) else ""
            out.append(run+pad+t.content+pad+run)
        elif t.type=="link_open":
            links.append(str(t.attrs.get("href") or ""));out.append("[" if web(links[-1]) else "")
        elif t.type=="link_close":
            href=links.pop();out.append(f"]({address(href)})" if web(href) else "")
        elif t.type=="image":
            href=str(t.attrs.get("src") or "");name=quoted(t.content or "图片")
            out.append(f"[{name}]({address(href)})" if web(href) and not links else name)
        elif t.type in ("strong_open","em_open","s_open"):out.append(("+",t.markup))
        elif t.type in ("strong_close","em_close","s_close"):out.append(("-",t.markup))
        else:out.append(quoted(t.content))
    done=""
    for i,piece in enumerate(out):
        if isinstance(piece,str):done+=piece;continue
        side,sign=piece
        after=next((p if isinstance(p,str) else p[1] for p in out[i+1:] if p),"")[:1]
        if side=="+":
            if done and not space(done[-1]) and not mark(done[-1]) and after and mark(after):done+=" "
            done+=sign
        else:
            done+=sign
            if len(done)>len(sign) and mark(done[-len(sign)-1]) and after and not space(after) and not mark(after):done+=" "
    # A line that begins like a heading or a list, although it is none.
    return START.sub(lambda m:m[1]+"".join(f"&#{ord(c)};" if not c.isalnum() else c for c in m[2]),done)


def web(url):return url.lower().startswith(("http://","https://","mailto:"))


def plain(text):
    """The same without any formatting."""
    kids=parser().parseInline(mended(text))[0].children or []
    return "".join(" " if t.type.endswith("break") else t.content for t in kids if t.content or t.type.endswith("break")).strip()


class Flow:
    """The answer as a row of pieces: a string is Markdown, everything else a component."""
    def __init__(self,text,pictures):
        self.parts=[];self.pictures=pictures;self.out=[]  # parts: a formula, or a picture with its title and its file.
        self.apart=False  # The last thing stood at the very start of a line.
        def slot(m):
            part=(m[3] or m[4] or "").strip() or local(m[6]) and (m[5],local(m[6]))
            if not part:return m[0]
            self.parts.append(part)
            return f"\ue000{len(self.parts)-1}\ue001"
        from markdown_it.tree import SyntaxTreeNode
        text=PARTS.sub(slot,re.sub("[\ue000-\ue002]","",text.replace("\r\n","\n")))
        for node in SyntaxTreeNode(parser().parse(text)).children:
            self.put("\n\n")
            self.block(node,"","")

    def put(self,text):
        """Text goes on in the same piece until a component comes. It begins with the least number of line ends before it."""
        body=text.lstrip("\n")
        if self.out and isinstance(self.out[-1],str):
            have=len(self.out[-1])-len(self.out[-1].rstrip("\n"))
            self.out[-1]+="\n"*max(0,len(text)-len(body)-have)+body
        elif body.strip():self.out.append(body)

    def part(self,item):
        self.out.append(item);self.apart=True

    def block(self,node,lead,rest):
        """lead stands before the first line, rest before the following ones."""
        kind=node.type
        if kind in ("paragraph","heading"):
            self.text(node.children[0].content if node.children else "",lead+("#"*int(node.tag[1])+" " if kind=="heading" else ""),rest)
        elif kind in ("bullet_list","ordered_list"):
            number=int(node.attrs.get("start",1)) if kind=="ordered_list" else None
            for i,item in enumerate(node.children):
                sign=f"{number+i}. " if number is not None else "- "
                if i:self.put("\n")
                self.inner(item.children,(rest if i else lead)+sign,rest+"    ")
        elif kind=="blockquote":self.inner(node.children,lead+"> ",rest+"> ")
        elif kind in ("fence","code_block"):self.code(node.content,(node.info or "").split(" ")[0] if kind=="fence" else "")
        elif kind=="table":self.table(node)
        elif kind=="hr":self.put("\n\n---\n\n")
        else:self.text(node.content or "",lead,rest)

    def inner(self,nodes,lead,rest):
        for i,node in enumerate(nodes):
            if not i and node.type in ("fence","code_block","table"):self.put(lead.rstrip()+" ")
            if i:
                # Behind code or a component the rest of a list item stands on its own.
                if self.apart and not rest.strip():rest=""
                self.put("\n")
            self.block(node,rest if i else lead,rest)
        if not nodes:self.put(lead)

    def text(self,source,lead,rest):
        parts=SLOT.split(source)
        for i,part in enumerate(parts):
            if i%2:
                self.shown(self.parts[int(part)]);lead=rest=""
                continue
            said=inline(part.strip("\n") if len(parts)>1 else part).strip()
            if said or len(parts)==1:self.put((lead+said).replace("\n","\n"+rest));self.apart=False
            elif lead.strip() and i==0:self.put(lead.rstrip()+" ")

    def shown(self,part):
        if isinstance(part,str):
            if key:=self.pictures.get(part):self.part(picture(key,"公式 "+part[:900]))
            else:self.code(part,"latex")
        elif key:=self.pictures.get(part[1]):self.part(picture(key,part[0] or named(part)))
        else:self.put(f"[图片 {quoted(named(part))}]");self.apart=False

    def code(self,text,name):
        fence="`"*max(3,1+max(map(len,re.findall(r"`+",text)),default=0))
        self.put(f"\n{fence}{name}\n"+text.strip("\n")+f"\n{fence}\n");self.apart=True

    def table(self,node):
        rows=[[c.children[0].content if c.children else "" for c in row.children] for part in node.children for row in part.children]
        heads=node.children[0].children[0].children
        side=[(re.search(r"text-align:(\w+)",str(c.attrs.get("style") or "")) or [0,"left"])[1] for c in heads]
        def name(part):return re.sub(r"\s+"," ",part) if isinstance(part,str) else named(part)
        full=lambda s:SLOT.sub(lambda m:"`"+name(self.parts[int(m[1])])+"`",s)
        cell=lambda s:inline(re.sub(r"(?i)<br\s*/?>","\n",full(s)))
        self.part({"tag":"table","page_size":max(1,min(10,len(rows)-1)),"row_height":"auto","row_max_height":"600px",
            "header_style":{"text_align":"left","text_size":"normal","background_style":"grey","bold":True,"lines":2},
            "columns":[{"name":f"c{i}","display_name":plain(full(h)) or " ","data_type":"markdown","width":"auto","horizontal_align":side[i]} for i,h in enumerate(rows[0])],
            "rows":[{f"c{i}":cell(v) for i,v in enumerate(row)} for row in rows[1:]]})


def named(part):return part[1].rpartition("/")[2] or part[0]


def weight(item):return len(json.dumps(item,ensure_ascii=False).encode())


def cut(piece,room=LIMIT):
    """Smaller pieces of one that is too large for a card: a table by its rows, a text by its lines."""
    if weight(piece)<=room:return [piece]
    if not isinstance(piece,str):
        if piece["tag"]!="table":return [piece]
        half=len(piece["rows"])//2
        if not half:
            short=max(40,room//(8*len(piece["columns"])))
            return [{**piece,"rows":[{k:v[:short]+("…" if len(v)>short else "") for k,v in row.items()} for row in piece["rows"]]}]
        return [x for rows in (piece["rows"][:half],piece["rows"][half:]) for x in cut({**piece,"rows":rows,"page_size":min(10,len(rows))},room)]
    out=[];now="";fence=""
    for line in piece.split("\n"):
        while weight(line)>room//2:  # One line without an end.
            head,line=line[:room//8],line[room//8:]
            out.append(now+head+("\n"+fence if fence else ""));now=(name+"\n") if fence else ""
        if now and weight(now)+weight(line)>room-200:
            out.append(now.rstrip("\n")+("\n"+fence.split()[0] if fence else ""))
            now=name+"\n" if fence else ""
            # A nested item at the start of a card would become code.
            if not fence:line=line.lstrip(" ")
        found=re.match(r"(`{3,})(\S*)",line)
        if found and not fence:fence,name=found[1],line
        elif fence and line.strip()==fence:fence=""
        now+=line+"\n"
    return [x for x in (*out,now) if x.strip()]


def sheets(text,pictures=None,above=()):
    """The elements of every card that this answer needs. The first one goes on below what stands `above`."""
    out=[[*above]];size,tables=sum(map(weight,above)),sum(x["tag"]=="table" for x in above)
    for piece in (p for whole in Flow(text,pictures or {}).out for p in cut(whole)):
        item={"tag":"markdown","content":piece.strip("\n")} if isinstance(piece,str) else piece
        if isinstance(piece,str) and not item["content"].strip():continue
        w=weight(item);t=item["tag"]=="table"
        if out[-1] and (size+w>LIMIT or t and tables>=TABLES or len(out[-1])>=100):out.append([]);size=tables=0
        out[-1].append(item);size+=w;tables+=t
    return out


def draft(text):
    """An answer that is still being written. A formula without an end is not shown yet."""
    at=max((m.end() for m in PARTS.finditer(text)),default=0)
    return text[:at]+OPEN.sub("",text[at:])


def card(elements,summary="",doing="",ended=""):
    """`doing`: it is going to be written on. What the robot is at stands below its words and has a name. So the other robots in a
    group know that the card is not finished, and do not take the one for the other. It is the last line of `doing`. The lines
    before it say what there is to know besides. `ended`: the line below a card that is finished."""
    config={"update_multi":True}
    if doing:
        notes,_,line=doing.rpartition("\n")
        elements=[*elements,*noted(notes.splitlines(),NOTES),light(line,OPENED)]
    else:
        config["streaming_mode"]=False
        if ended:elements=[*elements,light(ended,ENDED,"notation")]
    if summary:config["summary"]={"content":summary[:120]}
    return {"schema":"2.0","config":config,"body":{"elements":elements or [{"tag":"markdown","content":" "}]}}


def finished(payload):
    """Whether a card is complete. None: it does not say."""
    card=payload["card"] if isinstance(payload.get("card"),dict) else payload
    config,body=(card.get(k) if isinstance(card.get(k),dict) else {} for k in ("config","body"))
    if config.get("streaming_mode") or any(isinstance(x,dict) and x.get("element_id")==OPENED for x in body.get("elements") or []):return False
    return True if config.get("streaming_mode") is False else None


def bare(text):
    """Without any formatting, for a text that Feishu refuses."""
    return [{"tag":"div","text":{"tag":"plain_text","content":text[:9000]}}]


def light(line,name,size="normal"):
    """How things stand, in the colour of the sign that the line begins with."""
    colour=LIGHTS.get(line[:1])
    return {"tag":"div","text":{"tag":"plain_text","content":line[:3000],"text_size":size,**({"text_color":colour} if colour else {})},"element_id":name}


def noted(lines,name=""):
    """What there is to know besides the words, small and grey. Without a name it stays in the card like the words."""
    return [{"tag":"div","text":{"tag":"plain_text","content":"\n".join(lines)[:3000],"text_size":"notation","text_color":"grey"},**({"element_id":name} if name else {})}] if lines else []


def picture(key,name):
    return {"tag":"img","img_key":key,"alt":{"tag":"plain_text","content":name},"scale_type":"fit_horizontal"}


def brief(text):
    """The line that the list of chats shows."""
    for line in text.splitlines():
        line=re.sub(r"^\s*(?:(?:#{1,6}|[-*+]|\d{1,9}[.)])\s+|>\s*)*","",line)
        if line.strip() and not set(line.strip())<=set("`$|-:= "):
            try:return plain(line)[:120]
            except Exception:return line[:120]
    return ""


PIECES={"text","a","at","img","media","emotion","plain_text","link","code_span"}  # Of one line, as Feishu names them.


def said(node,doing=True):
    """The words of any card, whoever has made it, in the order in which they stand there. `doing`: also what a LabTwin is at."""
    if isinstance(node,list):
        rows=[said(x,doing) for x in node]
        return ("" if node and all(isinstance(x,dict) and x.get("tag") in PIECES for x in node) else "\n").join(r for r in rows if r)
    if not isinstance(node,dict) or not doing and node.get("element_id") in (OPENED,NOTES,ENDED):return ""
    kind=node.get("tag")
    if kind=="table" and isinstance(node.get("columns"),list):
        names=[c.get("name") for c in node["columns"]]
        cell=lambda v:said(v,doing) if isinstance(v,(dict,list)) else "" if v is None else str(v)
        rows=[[str(c.get("display_name") or "") for c in node["columns"]],["---"]*len(names),*[[cell(r.get(n)) for n in names] for r in node.get("rows") or []]]
        return "\n".join("| "+" | ".join(v.replace("\n"," ").replace("|","\\|") for v in row)+" |" for row in rows)
    # The cells of a table come back from Feishu in this shape.
    if isinstance(node.get("property"),dict):node=node["property"]
    if kind=="img":
        alt=str((node["alt"].get("content") if isinstance(node.get("alt"),dict) else "") or "")
        return "$$"+alt[3:]+"$$" if alt.startswith("公式 ") else "[图片"+(" "+alt if alt else "")+"]"
    # As Feishu writes them in a plain text. The name for "@_user_1" comes with the message.
    if kind=="at" and (node.get("user_name") or node.get("user_id")):return "@"+str(node["user_name"]) if node.get("user_name") else str(node["user_id"])
    if kind=="media":return "[视频]"
    if kind=="emotion":return f"[{node.get('emoji_type') or '表情'}]"
    link=node.get("href") if kind=="a" else node["url"].get("url") if kind=="link" and isinstance(node.get("url"),dict) else ""
    if not isinstance(link,str):link=""
    own=node.get("content") if isinstance(node.get("content"),str) else node.get("text") if isinstance(node.get("text"),str) else ""
    if own or link:
        own=re.sub(r"&#\d+;",lambda m:html.unescape(m[0]),str(own))
        return f"[{own}]({link})" if own and link and link!=own else own or link
    return "\n".join(x for k,v in node.items() if k not in ("config","behaviors","value","header_style","style","card_link") and isinstance(v,(dict,list)) for x in (said(v,doing),) if x)
