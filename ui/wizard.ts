import {CourseStrip} from "./zlc/fluent/index.js"
import {type Instance} from "./api.js"
import {area,field,input,wrap} from "./view.js"

export function course(labels:string[],i:number,msg:string){
  const c=new CourseStrip({label:"当前进度"})
  c.show({nodes:labels.map((label,n)=>({key:String(n),label,detail:"",title:label,state:n<i?"done":n===i?"current":"pending"})),words:msg})
  return c.root
}
export function identity(p:Partial<Instance>,edit=false){
  const name=input(p.name??"","例如 小林 · 薄膜实验"),domain=input(p.domain??"","例如 薄膜输运、光学仿真")
  const id=input(p.id??"","如 lin-film，需在本机唯一",32)
  id.readOnly=edit
  const scope=area(p.scope??"","回答范围","描述可回答的问题及需要本人确认的例外。",300)
  const avatar=input(p.avatar??"","如 林，作为本机列表标记",3)
  const root=wrap('vbox',field('机器人名',name),field('实例 ID',id),field("本机标记",avatar),field('专业方向',domain),field('回答范围',scope))
  const read=()=>({id:id.value.trim(),name:name.value.trim(),domain:domain.value.trim(),scope:scope.value.trim(),avatar:avatar.value.trim()||name.value.trim().slice(0,1)})
  return {root,read}
}
