"""Runs with python -I in a disposable, networkless container. Input is stdin only."""
import io
import json
import sys
import warnings
import xml.etree.ElementTree as ET
import zipfile

warnings.simplefilter("ignore")
buf=io.BytesIO(sys.stdin.buffer.read(67108865))
if buf.getbuffer().nbytes>67108864:raise SystemExit(2)
buf.seek(0)
kind=sys.argv[1]
out=[]
size=0
def add(section,text):
    global size
    value=f"\n\n[{section}]\n"+text.strip()
    size+=len(value.encode("utf8"))
    if size>7500000:raise SystemExit(3)
    out.append(value)

if kind=="pdf":
    from pypdf import PdfReader
    import logging
    logging.disable(logging.CRITICAL)
    reader=PdfReader(buf)
    if reader.is_encrypted and not reader.decrypt(""):raise SystemExit(4)
    if len(reader.pages)>2500:raise SystemExit(3)
    has_text=False
    for n,page in enumerate(reader.pages,1):
        text=page.extract_text() or ""
        if text.strip():has_text=True
        add("page "+str(n),text if text.strip() else "(无可提取文字，需人工查看图像)")
    if not has_text:raise SystemExit(5)
elif kind=="ipynb":
    for n,cell in enumerate(json.load(buf)["cells"],1):
        if cell["cell_type"] in ("markdown","code"):
            add("cell "+str(n),"".join(cell.get("source",[])))
elif kind=="xlsx":
    import openpyxl
    book=openpyxl.load_workbook(buf,read_only=True,data_only=False,keep_links=False)
    for sheet in book:
        if sheet.sheet_state=="visible":
            if (sheet.max_row or 0)>100000 or (sheet.max_column or 0)>5000:raise SystemExit(3)
            add(sheet.title,"")
            for n,row in enumerate(sheet.iter_rows(values_only=True),1):
                if n>100000:raise SystemExit(3)
                add("row "+str(n),"\t".join("" if v is None else str(v) for v in row))
elif kind in ("docx","pptx"):
    import re
    with zipfile.ZipFile(buf) as z:
        for name in sorted(z.namelist(),key=lambda v: int(re.search(r'(\d+)\.xml$',v)[1]) if re.search(r'(\d+)\.xml$',v) else 0):
            if name=="word/document.xml" or re.fullmatch(r"ppt/slides/slide\d+\.xml",name):
                if z.getinfo(name).file_size>30_000_000:raise SystemExit(3)
                data=z.read(name)
                if b"<!ENTITY" in data or b"<!DOCTYPE" in data:raise SystemExit(4)
                root=ET.fromstring(data)
                add(name,"\n".join("".join(t.text or "" for t in paragraph.iter() if t.tag.endswith("}t"))
                                   for paragraph in root.iter() if paragraph.tag.endswith("}p")))
else:raise SystemExit(4)
sys.stdout.buffer.write("".join(out).encode("utf8"))
