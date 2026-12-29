// Eyes and a hand for the tests on a Mac: osascript -l JavaScript mac_look.js tree | bounds | front | click <text> | drag <right> <down> | double | bar <minimize|maximize|close|over> | close | deny | allow | key <letter> [command] | type <text>
ObjC.import("CoreGraphics")
function run(args){
  const events=Application("System Events"),app=events.processes.byName("LabTwin")
  const window=()=>app.windows.length?app.windows[0]:null
  const get=(e,k)=>{try{const v=e[k]();return v==null?"":String(v)}catch{return ""}}
  // What is in the window, with the words that a person sees or a screen reader says.
  const all=()=>{
    const w=window();if(!w)return []
    let list=[];try{list=w.entireContents()}catch{}
    return list.map(e=>({e,role:get(e,"role"),text:[...new Set(["title","description","value"].map(k=>get(e,k)).filter(Boolean))].join(" | ")})).filter(x=>x.text)
  }
  const mouse=(x,y)=>{
    for(const kind of [$.kCGEventMouseMoved,$.kCGEventLeftMouseDown,$.kCGEventLeftMouseUp]){
      $.CGEventPost($.kCGHIDEventTap,$.CGEventCreateMouseEvent($(),kind,$.CGPointMake(x,y),$.kCGMouseButtonLeft));delay(0.12)
    }
  }
  const [what,...rest]=args
  // The middle of the title bar, or one of its buttons.
  if(what==="drag"||what==="double"||what==="bar"){
    app.frontmost=true;delay(0.5)
    const w=window(),[x,y]=w.position(),at=[what==="bar"?x+w.size()[0]-{minimize:115,maximize:69,close:23,over:23}[rest[0]]:x+w.size()[0]*0.6,y+16]
    const send=(kind,px,py,count)=>{const e=$.CGEventCreateMouseEvent($(),kind,$.CGPointMake(px,py),$.kCGMouseButtonLeft);if(count)$.CGEventSetIntegerValueField(e,$.kCGMouseEventClickState,count);$.CGEventPost($.kCGHIDEventTap,e);delay(0.05)}
    send($.kCGEventMouseMoved,...at)
    if(what==="bar"){
      send($.kCGEventMouseMoved,at[0]+1,at[1])
      if(rest[0]!=="over"){delay(0.2);send($.kCGEventLeftMouseDown,...at,1);delay(0.1);send($.kCGEventLeftMouseUp,...at,1)}
      if(rest[0]==="minimize")return "pressed"
    }else if(what==="double")for(const n of [1,2]){send($.kCGEventLeftMouseDown,...at,n);send($.kCGEventLeftMouseUp,...at,n)}
    else{
      const by=rest.map(Number);send($.kCGEventLeftMouseDown,...at,1)
      for(let n=1;n<=10;n++)send($.kCGEventLeftMouseDragged,at[0]+by[0]*n/10,at[1]+by[1]*n/10,1)
      send($.kCGEventLeftMouseUp,at[0]+by[0],at[1]+by[1],1)
    }
    delay(1);const now=window();return [x,y,...w.size()].join(",")+" -> "+[...now.position(),...now.size()].join(",")
  }
  if(what==="tree")return all().map(x=>x.role+"  "+x.text.replace(/\s+/g," ").slice(0,160)).join("\n")||"nothing"
  if(what==="bounds"){const w=window();return w?[...w.position(),...w.size()].join(","):""}
  if(what==="click"){
    app.frontmost=true
    for(let n=0;n<20;n++){
      const things=all(),words=x=>x.text.split(" | ").map(t=>t.trim())
      const found=[t=>t===rest[0],t=>t.startsWith(rest[0])].map(fits=>things.filter(x=>words(x).some(fits))).find(x=>x.length)??[]
      const hit=found.find(x=>/Button|Link|Radio|Check|PopUp/.test(x.role))??found[0]
      if(hit){const [x,y]=hit.e.position(),[w,h]=hit.e.size();mouse(x+w/2,y+h/2);return "clicked "+hit.role+" "+rest[0]}
      delay(0.5)
    }
    return "not there: "+rest[0]
  }
  // Out of whatever dialog of LabTwin is open.
  if(what==="close"){
    const hit=all().find(x=>/Button/.test(x.role)&&["关闭","取消","完成"].includes(x.text.split(" | ")[0].trim()))
    if(!hit)return "nothing to close"
    const [x,y]=hit.e.position(),[w,h]=hit.e.size();mouse(x+w/2,y+h/2);return "closed with "+hit.text
  }
  // The question about the local network, which macOS asks for LabTwin and for the Python of these tests.
  if(what==="deny"||what==="allow"){
    let said="no question";try{for(const w of events.processes.byName("UserNotificationCenter").windows())
      for(const e of w.entireContents())if((what==="deny"?/^Don.t Allow$/:/^(Allow|OK)$/).test(get(e,"title"))){said=w.entireContents().map(x=>get(x,"value")).filter(Boolean).join(" ")||what;e.click();break}}catch{}
    return said
  }
  if(what==="key"){events.keystroke(rest[0],rest[1]?{using:rest[1]+" down"}:{});return "key "+rest.join(" ")}
  if(what==="type"){events.keystroke(rest[0]);return "typed"}
  // The words of the question that macOS itself asks.
  if(what==="front"){
    let said=[];for(const name of ["CoreServicesUIAgent","UserNotificationCenter"])for(const w of (()=>{try{return events.processes.byName(name).windows()}catch{return []}})())
      for(const e of (()=>{try{return w.entireContents()}catch{return []}})()){const t=[get(e,"title"),get(e,"value")].filter(Boolean).join(" | ");if(t)said.push(get(e,"role")+"  "+t)}
    return said.join("\n")||"no question"
  }
}
