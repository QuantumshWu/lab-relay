"""What the twin knows for everybody. The shared experience is a folder, /knowledge in every desk: a file for each thing, and MEMORY.md
with a line for each, as Claude Code keeps its own memory. The brains read and write it by themselves. Here is what happens without a
desk: what was heard in a group (room.py), and once what the versions before 2.0 have kept."""
import contextlib
import logging
from pathlib import Path
import re
import secrets
import sqlite3
import time
import attachments
from attachments import Problem,stamp

log=logging.getLogger(__name__)
SOUL=Path("/opt/data/SOUL.md")  # With the list of what the twin was taught.
BEFORE=Path("/opt/data/labtwin-learning.sqlite3")
INDEX="MEMORY.md"
MOST=25_000  # Bytes of the list, from its end: the newest. As much of it is shown to a brain (claude.py).
FIELDS={"plot":"绘图","report":"排版","reply":"答复"}  # What a person could have kept before 2.0.


def taught():
    try:return SOUL.read_text("utf8").strip()
    except OSError:return ""


async def index():
    try:return (await attachments.read(INDEX,knowledge=True))[-MOST:].decode("utf8","ignore").strip()
    except Problem:return ""


async def add(file,text,**where):
    """As a new file, or below what stands in the one that is there."""
    try:await attachments.write(file,text.encode(),**where)
    except Problem:await attachments.write(file,b"\n"+text.encode(),True,**where)


async def keep(things,known):
    """[{"title","text","file"}] from the talk in a group. With the file of an entry in the list `known` it is added to that entry."""
    there=set(re.findall(r"\]\(([^()/]+)\)",known))
    for x in things:
        title,text=" ".join(str(x.get("title") or "").split()),str(x.get("text") or "").strip()
        if not title or not text:continue
        file=x["file"] if x.get("file") in there else f"{attachments.local(time.time()):%Y%m%d}-{secrets.token_hex(4)}.md"
        await add(file,f"# {title}\n\n{text}\n\n（{stamp(time.time())}，在群里听到）\n",knowledge=True)
        await add(INDEX,f"- [{title}]({file})",knowledge=True)


async def carry_over():
    """Once. The database stays as it is, with a mark that it was read."""
    if not BEFORE.is_file():return
    try:
        with contextlib.closing(sqlite3.connect(BEFORE)) as db:
            if db.execute("pragma user_version").fetchone()[0]>=2:return
            rows=db.execute("SELECT id,title,body,CASE status WHEN 'pending' THEN '（听说，未核实）' ELSE '' END,updated FROM entries WHERE status IN ('published','pending') ORDER BY updated,id").fetchall()
            kept={}  # Before 1.6 there were none.
            if db.execute("SELECT 1 FROM sqlite_master WHERE name='preferences'").fetchone():
                for actor,kind,value in db.execute("SELECT actor,kind,value FROM preferences ORDER BY kind"):kept.setdefault(actor,[]).append(f"- {FIELDS.get(kind,kind)}偏好：{value}")
            for uid,title,body,mark,at in rows:
                with contextlib.suppress(Problem):await attachments.write(uid+".md",f"# {title}\n\n{mark}{body}\n\n（{stamp(at)}）\n".encode(),knowledge=True)
            if rows:await add(INDEX,"\n".join(f"- [{title}]({uid}.md){mark}" for uid,title,_,mark,_ in rows),knowledge=True)
            for actor,lines in kept.items():await add(INDEX,"\n".join(lines),person=actor)
            db.execute("pragma user_version=2")
        log.info("The experience of the version before was carried over: %d entries",len(rows))
    except (sqlite3.Error,OSError,Problem) as e:log.warning("What the version before has kept was not carried over: %s",type(e).__name__)
