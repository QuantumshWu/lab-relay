"""A model that does what the words tell it, in the place of the real one. It shows that everything around a model works, and nothing about how a model decides.
The script stands in the words of the person, one step a line. The last words that have one count.
  !!say <text>              words before the next step, or the answer
  !!slow <seconds> <text>   the same, written slowly
  !!tool <name> <json>      a tool that it is offered
  !!fail <status> <text>    it refuses to answer
Without a script the answer is "ok: " and the last words. Who asks for an exact text gets this text.
It speaks as Anthropic's Messages API and as OpenAI's Responses API, so the real Claude Code and the real Codex can ask it:
  python -B tests/scripted.py LabTwin.exe    each of them once, as the window does it for "测试连接" (Claude Code: LABRELAY_CLAUDE_TEST=<path>)"""
import http.server,json,os,re,subprocess,sys,threading,time,uuid
from pathlib import Path


class Refused(Exception):
    def __init__(self,status,text):super().__init__(text);self.status,self.text=status,text


def plan(said,offered):
    """`said`: ("words",text) and ("result",text) in the order of the conversation. What comes next: words with the seconds that they take, and a tool or None."""
    steps,done,last=[],0,""
    for kind,text in said:
        if kind=="result":done+=1;continue
        last=text;script=[l.strip()[2:].partition(" ")[::2] for l in text.splitlines() if l.strip().startswith("!!")]
        if script:steps,done=script,0
    words=[]
    for verb,rest in steps:
        if verb=="tool":
            name,_,given=rest.partition(" ")
            if not done and name in offered:return words,(name,json.loads(given or "{}"))
            done-=1;words=[]
        elif verb=="fail" and not done:status,_,why=rest.partition(" ");raise Refused(int(status),why)
        elif verb=="slow":seconds,_,text=rest.partition(" ");words.append((float(seconds),text))
        elif verb=="say":words.append((0,rest))
    exact=re.search(r"exact text (\w+)",last)
    return words or [(0,exact[1] if exact else "ok: "+last.strip()[-200:])],None


def text_of(content):return content if isinstance(content,str) else "\n".join(c.get("text","") for c in content or [] if isinstance(c,dict))
def new(kind):return kind+"_"+uuid.uuid4().hex


def claude(body):
    """The answer as the Messages API streams it."""
    said=[]
    for m in body["messages"]:
        for c in m["content"] if isinstance(m["content"],list) else [{"type":"text","text":m["content"]}]:
            if c["type"]=="tool_result":said.append(("result",text_of(c.get("content"))))
            elif c["type"]=="text" and m["role"]=="user" and not c["text"].startswith("<system-reminder>"):said.append(("words",c["text"]))
    words,tool=plan(said,{t.get("name") for t in body.get("tools") or []});n=-1
    yield {"type":"message_start","message":{"id":new("msg"),"type":"message","role":"assistant","model":body.get("model"),"content":[],"stop_reason":None,"stop_sequence":None,"usage":{"input_tokens":10,"output_tokens":1}}}
    for n,(seconds,text) in enumerate(words):
        yield {"type":"content_block_start","index":n,"content_block":{"type":"text","text":""}};pieces=re.findall(r"\s*\S+",text) or [text]
        for p in pieces:yield {"type":"content_block_delta","index":n,"delta":{"type":"text_delta","text":p}};time.sleep(seconds/len(pieces))
        yield {"type":"content_block_stop","index":n}
    if tool:
        yield {"type":"content_block_start","index":n+1,"content_block":{"type":"tool_use","id":new("toolu"),"name":tool[0],"input":{}}}
        yield {"type":"content_block_delta","index":n+1,"delta":{"type":"input_json_delta","partial_json":json.dumps(tool[1])}}
        yield {"type":"content_block_stop","index":n+1}
    yield {"type":"message_delta","delta":{"stop_reason":"tool_use" if tool else "end_turn","stop_sequence":None},"usage":{"output_tokens":5}}
    yield {"type":"message_stop"}


def codex_tools(body):
    """Each tool with the namespace in which Codex puts some of them. Some stand between the messages."""
    rows=[*(body.get("tools") or []),*[t for i in body["input"] if i.get("type")=="additional_tools" for t in i["tools"]]]
    return {t.get("name") or t["type"]:space for r in rows for space,t in ([(r["name"],x) for x in r["tools"]] if r.get("type")=="namespace" else [(None,r)])}


def codex(body):
    """The answer as the Responses API streams it."""
    said=[]
    for i in body["input"]:
        kind=i.get("type","message")
        if kind.endswith("_output"):said.append(("result",text_of(i.get("output"))))
        # Codex puts in notes of its own in the person's name. What a robot passes on stands in tags, too.
        elif kind=="message" and i.get("role")=="user" and not re.match("<(?!message|room|labtwin)",text_of(i["content"])):said.append(("words",text_of(i["content"])))
    tools=codex_tools(body);words,tool=plan(said,tools);items=[];r=new("resp")
    yield {"type":"response.created","response":{"id":r,"status":"in_progress"}}
    for seconds,text in words:
        item={"type":"message","role":"assistant","id":new("msg"),"status":"completed","phase":"commentary" if tool else "final_answer","content":[{"type":"output_text","text":text,"annotations":[]}]};pieces=re.findall(r"\s*\S+",text) or [text]
        yield {"type":"response.output_item.added","output_index":len(items),"item":{**item,"status":"in_progress","content":[]}}
        for p in pieces:yield {"type":"response.output_text.delta","item_id":item["id"],"output_index":len(items),"content_index":0,"delta":p};time.sleep(seconds/len(pieces))
        yield {"type":"response.output_item.done","output_index":len(items),"item":item};items.append(item)
    if tool:
        item={"type":"function_call","id":new("fc"),"call_id":new("call"),"name":tool[0],"arguments":json.dumps(tool[1]),"status":"completed",**({"namespace":tools[tool[0]]} if tools[tool[0]] else {})}
        yield {"type":"response.output_item.done","output_index":len(items),"item":item};items.append(item)
    yield {"type":"response.completed","response":{"id":r,"status":"completed","output":items,"usage":{"input_tokens":10,"output_tokens":5,"total_tokens":15}}}


class Endpoint(http.server.BaseHTTPRequestHandler):
    def log_message(self,*a):pass
    def do_GET(self):self.send_error(404)
    def do_CONNECT(self):self.send_error(403)  # It is also the proxy, so nothing else of the internet is reached.
    def give(self,data,kind="application/json",status=200):
        self.send_response(status);self.send_header("Content-Type",kind);self.send_header("Content-Length",str(len(data)));self.end_headers();self.wfile.write(data)
    def do_POST(self):
        raw=self.rfile.read(int(self.headers.get("Content-Length") or 0));path=self.path.partition("?")[0]
        if path.endswith("/count_tokens"):return self.give(b'{"input_tokens":10}')
        speak={"/v1/messages":claude,"/v1/responses":codex}.get(path)
        if not speak:return self.send_error(404)
        body=json.loads(raw);tools=codex_tools(body) if speak is codex else {t.get("name"):None for t in body.get("tools") or []}
        self.server.asked.append({"by":speak.__name__,"tools":sorted(tools),"raw":raw.decode()})
        try:
            events=speak(body);first=next(events)
            if not body.get("stream"):return self.give(json.dumps(whole([first,*events])).encode())
            self.send_response(200);self.send_header("Content-Type","text/event-stream");self.end_headers()
            for e in (first,*events):self.wfile.write(f"event: {e['type']}\ndata: {json.dumps(e)}\n\n".encode());self.wfile.flush()
        except Refused as no:self.give(json.dumps({"type":"error","error":{"type":"api_error","message":no.text}}).encode(),status=no.status)
        except OSError:pass  # Whoever asked has gone.


def whole(events):
    """A streamed answer of the Messages API in one piece."""
    blocks=[]
    for e in events:
        if e["type"]=="content_block_start":blocks.append({**e["content_block"]})
        elif e["type"]=="content_block_delta":blocks[-1].update({"input":json.loads(e["delta"]["partial_json"])} if "partial_json" in e["delta"] else {"text":blocks[-1]["text"]+e["delta"]["text"]})
    return {**events[0]["message"],"content":blocks,**events[-2]["delta"]}


class Model(http.server.ThreadingHTTPServer):
    """`with Model() as m`: m.base is its address, m.asked what it was asked."""
    daemon_threads=True
    def __init__(self,port=0):super().__init__(("127.0.0.1",port),Endpoint);self.asked=[];self.base=f"http://127.0.0.1:{self.server_port}";threading.Thread(target=self.serve_forever,daemon=True).start()
    def __exit__(self,*a):self.shutdown();super().__exit__(*a)
    def env(self):
        """For Codex and Claude Code: this model, and no way to anywhere else."""
        return dict(CODEX_API_KEY="test-only",OPENAI_BASE_URL=self.base+"/v1",OPENAI_MODEL="gpt-5.4",ANTHROPIC_BASE_URL=self.base,ANTHROPIC_API_KEY="test-only",CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC="1",
            DISABLE_AUTOUPDATER="1",HTTP_PROXY=self.base,HTTPS_PROXY=self.base,ALL_PROXY=self.base,NO_PROXY="localhost,127.0.0.1")


# What could do something on the PC itself. A robot gets this only as a tool of its desk.
HANDS={"Bash","PowerShell","Read","Write","Edit","Glob","Grep","WebFetch","shell","shell_command","exec_command","apply_patch","view_image"}
def main():
    from local_codex import HIDDEN,system,test_profile
    exe=Path(sys.argv[1]).resolve()
    for name,path in ("codex",""),("claude",os.getenv("LABRELAY_CLAUDE_TEST","")):
        if name=="claude" and not path:continue
        with test_profile() as folder,Model() as model:
            home=Path(folder);env={**system(folder),"LABRELAY_HOME":str(home/"robots"),"CODEX_HOME":str(home/".codex"),"CLAUDE_CONFIG_DIR":str(home/".claude"),**model.env()}
            for note in home/".codex/AGENTS.md",home/".claude/CLAUDE.md":note.parent.mkdir(exist_ok=True);note.write_text("PRIVATE_NOTE",encoding="utf8")
            r=subprocess.run([exe,"--check-model",name,path],cwd=folder,env=env,timeout=75,capture_output=True,**HIDDEN);print(name,r.returncode,r.stdout.decode().strip(),r.stderr.decode()[-300:])
            assert r.returncode==0 and json.loads(r.stdout)["ready"] and [a["by"] for a in model.asked]==[name]*len(model.asked)!=[]
            for a in model.asked:assert "PRIVATE_NOTE" not in a["raw"] and not HANDS.intersection(a["tools"]),a["tools"]
        print("tools:",*sorted({t for a in model.asked for t in a["tools"]}) or ["none"])
        print("PASS: the real",name,"answers for a robot, without the private notes of this PC and without a tool that could touch it")


if __name__=="__main__":main()
