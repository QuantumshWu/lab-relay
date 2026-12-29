"""The Markdown of an answer as cards (cards.py) and as LaTeX (research.py). How Feishu shows such a card, and whether LaTeX takes the source, is not proven here."""
from common import *
import json
import cards,research

TABLE="| 物理量 | 结果 |\n|---|---:|\n| 首峰时刻 | 115.402 ns |\n| 出射效率 | **79.2079%** |"
def tags(sheet):return [e["tag"] for e in sheet]
def back(text,pictures=None):return "\n".join(cards.said(cards.card(s)) for s in cards.sheets(text,pictures))


@case
async def tables():
    """A table is a table and code stays code. Feishu takes five tables and 30 KB in one card, the rest goes into the next one, and nothing gets lost."""
    one,=cards.sheets("# 报告\n"+TABLE+"\n\n见附件。");same(tags(one),["markdown","table","markdown"]);grid=one[1];same(([c["display_name"] for c in grid["columns"]],grid["rows"][1]["c1"],grid["columns"][1]["horizontal_align"]),(["物理量","结果"],"**79.2079%**","right"))
    code,=cards.sheets("~~~text\n"+TABLE+"\n~~~\n`$$x$$`");same(tags(code),["markdown"]);assert TABLE in code[0]["content"] and "`$$x$$`" in code[0]["content"]
    same([tags(s).count("table") for s in cards.sheets("\n\n正文\n\n".join([TABLE]*7))],[5,2]);many="| n |\n|---|\n"+"".join(f"| 行 {n} |\n" for n in range(3000));long="".join(f"第 {n} 行：Ω = {n} kHz。\n\n" for n in range(3000));code="```py\n"+"".join(f"x{n}=1\n" for n in range(5000))+"```"
    for text,last in ((many,"行 2999"),(long,"第 2999 行"),(code,"x4999=1"),("长"*60000,"长")):
        made=cards.sheets(text);assert len(made)>1 and last in cards.said(cards.card(made[-1]));assert all(len(json.dumps(cards.card(s),ensure_ascii=False).encode())<26_000 for s in made)
    assert all(e["content"].startswith("```py\n") and e["content"].endswith("\n```") for s in cards.sheets(code) for e in s);same(sum(e["content"].count("长") for s in cards.sheets("长"*60000) for e in s),60000)


@case
async def formulas():
    """A formula is a picture, and reads as a formula again when the card is quoted. Without a picture it stays as it was written. A half one is not shown while the answer is being written."""
    text="含时演化\n\n$$H=\\begin{pmatrix}0&\\Omega/2\\\\ \\Omega/2&-\\Delta\\end{pmatrix}$$\n\n其中 `a_b`，再有 \\[x^2\\] 和\n\n1. 一 $$x^2$$ 后\n2. 二\n\n```\n$$no$$\n```";a,b=cards.formulas(text)
    one,=cards.sheets(text,{a:"img_1",b:"img_2"});same([e["img_key"] for e in one if e["tag"]=="img"],["img_1","img_2","img_2"]);again=back(text,{a:"img_1",b:"img_2"});assert f"$${a}$$" in again and "含时演化" in again and "`a_b`" in again and "2. 二" in again,again
    assert a in back(text);same(cards.draft("先看\n\n$$H=\\begin{pmatrix}0&").strip(),"先看");same(cards.draft("价格 $5，`$$` 与 $$a$$"),"价格 $5，`$$` 与 $$a$$")


@case
async def characters():
    """What is no formatting stands there as it was written, and nothing that a model writes can call somebody or hide something. Bold words next to Chinese stay bold."""
    for text in ("a < b > c & d; 2 * 3 * 4; snake_case_name","约 ~5 MHz~ 和 [1]、(2)","\\alpha 与 $5 和 $6","表 | 不是表 |","<at id=all></at> <b>x</b>","1986. 那一年"):same(back(text),text)
    assert "<at" not in str(cards.sheets("<at id=all></at>")) and "**注意：** 功率" in back("**注意：**功率不要超过 30 mW");same(back("[这里](https://example.com/a_(b))"),"[这里](https://example.com/a_%28b%29)")
    one,=cards.sheets("看 ![频谱](out/a.png) 和 ![](b.png)\n\n![网](https://example.com/z.png)",{"out/a.png":"img_1"});same(tags(one),["markdown","img","markdown"]);assert "b.png" in str(one) and "[网](https://example.com/z.png)" in str(one)


@case
async def others():
    """The words of a card, whoever has made it: in Feishu's own form, and in the form in which it gives the cards of others. An open card says that it is one."""
    told={"title":"告警","elements":[[{"tag":"text","text":"真空"},{"tag":"a","text":"看这里","href":"https://example.com"},{"tag":"at","user_id":"ou_x","user_name":"Ben"}],[{"tag":"img","image_key":"k"}]]}
    assert "真空[看这里](https://example.com)@Ben\n[图片]" in cards.said(told),cards.said(told)
    cell=lambda *pieces:{"tag":"markdown","id":"_4","property":{"originTag":"markdown","markdownElements":[],"elements":[{"id":"0_0","tag":t,"property":p} for t,p in pieces]}}
    grid={"tag":"table","columns":[{"name":"c0","display_name":"量"},{"name":"c1","display_name":"值"},{"name":"c2","display_name":"次数"}],"rows":[
        {"c0":cell(("plain_text",{"content":"功率"})),"c1":cell(("plain_text",{"content":"3 mW","textStyle":{"attributes":["bold"]}}),("plain_text",{"content":"，稳定"})),"c2":0},
        {"c0":cell(("link",{"content":"手册","url":{"url":"https://example.com"}})),"c1":cell(("code_span",{"content":"scan()"})),"c2":None}]}
    same(cards.said(grid),"| 量 | 值 | 次数 |\n| --- | --- | --- |\n| 功率 | 3 mW，稳定 | 0 |\n| [手册](https://example.com) | scan() |  |")
    one,=cards.sheets("好");same([cards.finished(cards.card(one)),cards.finished(cards.card(one,doing="正在写")),cards.finished(told)],[True,False,None]);same(cards.brief("```\n\n## **结果**：3 mW\n更多"),"结果：3 mW")


@case
async def paper():
    """The same answer as LaTeX: formulas as they are, everything else can do nothing there. A formula in any environment fits into a picture."""
    source=research.Document("# 功率 100% & 更多\n\n价格 $5，功率 $P_0$，\\(c\\)，\\input{x}\n\n$$\\eta=1$$\n\n```\na\\b{c} % $x$\n```\n\n"+TABLE+"\n\n![图](a.png) [链](https://example.com/a%20b#c)").source.split(r"\begin{document}")[1]
    for part in (r"\section{功率 100\% \& 更多}",r"价格 \$5，功率 $P_0$，$c$，\textbackslash{}input\{x\}",r"\[\eta=1\]",r"a\textbackslash{}b\{c\} % $x$",r"\textbf{79.2079\%}",r"\href{https://example.com/a\%20b\#c}{链}"):assert part in source,(part,source)
    for name,inner in (("align","aligned"),("gather*","gathered"),("eqnarray","aligned")):assert "{"+inner+"}" in (made:=research.formula(f"\\begin{{{name}}}a&=b\\label{{x}}\\end{{{name}}}")) and "label" not in made


main()
