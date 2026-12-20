"""Synthetic long and structured documents in the isolated production reader."""
import io,json,subprocess,zipfile
from windows_runtime import DOCKER,ENGINE,PY,ROOT,ENV,app

def read(extension,raw,rc=0):
    code=(ROOT/"assets/guides/reader.py").read_text(encoding="utf8")
    p=subprocess.run([DOCKER,*ENGINE,"run","--rm","--pull","never","-i","--network","none","--read-only","--user","hermes",
        "--cap-drop","ALL","--security-opt","no-new-privileges","--memory","1g","--cpus","1","--pids-limit","48",
        "--tmpfs","/tmp:rw,noexec,nosuid,size=32m","--entrypoint",PY,tag,"-I","-B","-c",code,extension],
        input=raw,capture_output=True,env=ENV,timeout=120,creationflags=subprocess.CREATE_NO_WINDOW)
    assert p.returncode==rc,(extension,p.returncode,p.stderr[-300:])
    return p.stdout.decode("utf8")

def package(files):
    out=io.BytesIO()
    with zipfile.ZipFile(out,'w',zipfile.ZIP_DEFLATED) as z:
        for k,v in files.items():z.writestr(k,v)
    return out.getvalue()

def main():
    from reportlab.pdfgen.canvas import Canvas
    from openpyxl import Workbook
    raw=io.BytesIO()
    doc=Canvas(raw)
    for i in range(1,164):
        for j in range(20):doc.drawString(50,750-j*24,f"page-{i} observation {j} reference angle 1.0000123 mrad")
        if i==163:doc.drawString(50,120,"LAST_PAGE_DATA 0.03 mm")
        doc.showPage()
    doc.save()
    result=read("pdf",raw.getvalue())
    assert len(result)>140000 and result.index("[page 163]")<result.index("LAST_PAGE_DATA 0.03 mm")
    blank=io.BytesIO();doc=Canvas(blank);doc.showPage();doc.save()
    assert read("pdf",blank.getvalue(),5)==""
    def xml(title):
        return f'<d:doc xmlns:d="urn:synthetic"><d:p><d:r><d:t>{title}</d:t></d:r></d:p></d:doc>'
    data=package({"word/document.xml":xml("误差 ≤ 20 μm"),"word/comments.xml":xml("ignored")})
    result=read("docx",data)
    assert "误差 ≤ 20 μm" in result and "ignored" not in result
    result=read("pptx",package({"ppt/slides/slide10.xml":xml("Ten"),"ppt/slides/slide2.xml":xml("Two")}))
    assert result.index("Two")<result.index("Ten")
    b=Workbook();tab=b.active;tab.append(["input","result"]);tab.append([3.25,"=A2*2"])
    hidden=b.create_sheet("hidden");hidden.append(["not for study"]);hidden.sheet_state="hidden"
    raw=io.BytesIO();b.save(raw)
    result=read("xlsx",raw.getvalue())
    assert "=A2*2" in result and "3.25" in result and "not for study" not in result
    sample={"cells":[{"cell_type":"code","source":["raise Exception('must not run')"],"outputs":["ignored"]}]}
    result=read("ipynb",json.dumps(sample).encode())
    assert "must not run" in result and "ignored" not in result
    print("PASS: 163-page PDF to final observation, blank refused, Office text and notebook source without execution")

if __name__=="__main__":
    tag=app("--image-info")["tag"]
    main()
