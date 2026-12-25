import {createRequire} from "node:module";
import {resolve,dirname} from 'node:path';
import {fileURLToPath} from 'node:url';
import {execFileSync} from 'node:child_process';
import {existsSync,readFileSync,writeFileSync,mkdirSync,copyFileSync} from "node:fs";
import {createHash} from 'node:crypto';
const root=resolve(dirname(fileURLToPath(import.meta.url)),'..');
process.chdir(root);
const req=createRequire(existsSync('node_modules/esbuild')?resolve("package.json"):resolve("../Zou_lab_control_v3/apps/atom-workbench/package.json"));
execFileSync(process.execPath,[req.resolve('typescript/bin/tsc'),'-p','tsconfig.json'],{stdio:'inherit',windowsHide:true});
mkdirSync('build/web',{recursive:true});
const {build}=req('esbuild');
const get=f=>readFileSync(f,'utf8');
const mac=process.platform==='darwin',define={__MAC__:String(mac)};
for(const [key,f] of Object.entries({TEMPLATE:'assets/author/template.md',VERSION:'package.json',IMAGE:'assets/runtime/compose.yaml'})){
  const s=get(f);define['__'+key+'__']=JSON.stringify(key==='VERSION'?JSON.parse(s).version:key==='IMAGE'?s.match(/image: ([^@\s]+)/)[1]:s);
}
if(JSON.parse(get('package.json')).version!==get('native/Cargo.toml').match(/^version = "([^"]+)"/m)[1])throw Error("Version mismatch");
for(const [entry,name] of [['ui/app.ts','app'],['ui/zlc/scale.ts','scale']]){
  await build({entryPoints:[entry],format:'iife',target:'es2022',bundle:true,minify:true,define,outfile:'build/web/'+name+'.js'});
}
// The fonts of Windows may only be used there. A Mac gets Selawik, the free font that Microsoft made with the widths of Segoe UI.
function faces(){
  const file='build/Selawik_Release.zip',right=()=>existsSync(file)&&createHash('sha256').update(readFileSync(file)).digest('hex')==='3f62c51e05e3b5a1e6241cf92a371f0be2ea1183aa87b30718bbd40832a8d423';
  if(!right())execFileSync('curl',['-fsSL','--retry','3','-o',file,'https://github.com/microsoft/Selawik/releases/download/1.01/Selawik_Release.zip'],{stdio:'inherit'});
  if(!right())throw Error('Selawik_Release.zip has another checksum');
  return [[400,'selawk'],[600,'selawksb']].map(([weight,name])=>
    `@font-face{font-family:"Segoe UI";font-weight:${weight};src:url(data:font/woff2;base64,${execFileSync('unzip',['-p',file,name+'.woff2']).toString('base64')}) format("woff2")}`);
}
copyFileSync('ui/index.html','build/web/index.html');
writeFileSync('build/web/style.css',[get('ui/zlc/tokens.css'),get('ui/zlc/fluent.css').replace('@import url("tokens.css");',''),get('ui/zlc/title_bar.css'),get('ui/app.css'),...(mac?[...faces(),get('ui/mac.css')]:[])].join('\n'));

