// Offline publisher for the public LabTwin channel. No HTTP, Git or shell commands.
import { createHash, createPrivateKey, createPublicKey, generateKeyPairSync,
  constants, sign, verify } from "node:crypto";
import { readFileSync, writeFileSync, realpathSync, mkdirSync, existsSync, readdirSync } from "node:fs";
import { resolve, relative, dirname, join, isAbsolute } from "node:path";
import { fileURLToPath } from "node:url";

const project = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const digest = bytes => createHash("sha256").update(bytes).digest("hex");
const serialize = value => JSON.stringify(value, null, 2) + "\n";
const write = (file, bytes) => writeFileSync(file, bytes, {flag: "wx", mode: 0o600});
const gen = () => generateKeyPairSync("rsa", {modulusLength:3072, publicExponent:65537});
const pss = key => ({key, padding:constants.RSA_PKCS1_PSS_PADDING, saltLength:32});
function channel(repo, key) {
  if (!/^[a-zA-Z0-9](?:[a-zA-Z0-9-]{0,37}[a-zA-Z0-9])?\/[a-zA-Z0-9_.-]{1,100}$/.test(repo) ||
      [".",".."].includes(repo.split("/")[1])) throw Error("仓库格式应为 owner/repo。");
  const jwk = key.export({format:"jwk"});
  if (jwk.kty!=="RSA" || jwk.e!=="AQAB" || Buffer.from(jwk.n,"base64url").length!==384)
    throw Error("仅支持指数 65537 的 RSA-3072 密钥。");
  return {repo, publicKey:jwk.n, auto:false};
}
// The program for Windows, the zipped app for a Mac, or the archive for a Linux server, each with a description of its own.
function packageOf(bytes) {
  const kind={MZ:{file:"LabTwin.exe",feed:"labrelay.json"},PK:{file:"LabTwin-macos.zip",feed:"labrelay-macos.json"},"\x1f\x8b":{file:"LabTwin-linux-x64.tar.gz",feed:"labrelay-linux.json"}}[bytes.toString("latin1",0,2)];
  if (!kind || bytes.length > 128*1024*1024) throw Error("只接受不超过 128 MiB 的 Windows 可执行文件、macOS 应用压缩包或 Linux 压缩包。");
  return kind;
}
function makeManifest(repo, version, bytes, privateKey) {
  if (!/^(0|[1-9][0-9]{0,5})\.(0|[1-9][0-9]{0,5})\.(0|[1-9][0-9]{0,5})$/.test(version))
    throw Error("发行版本须为标准三段数字。");
  const {file}=packageOf(bytes), sha256=digest(bytes), size=bytes.length;
  const payload=Buffer.from(["LabTwin-release-v1", repo, version, file, size, sha256, ""].join("\n"));
  const signature=sign("sha256",payload,pss(privateKey));
  if(!verify("sha256",payload,pss(createPublicKey(privateKey)),signature)) throw Error("签名自检失败。");
  return {format:"LabTwin-release-v1", repo, version, size, sha256, signature:signature.toString("base64url")};
}
function outside(parent, child) {
  const rel=relative(parent,child);
  return isAbsolute(rel) || rel===".." || rel.startsWith("../") || rel.startsWith("..\\");
}
function makeSkills(repo, revision, key) {
  if (!Number.isSafeInteger(revision) || revision<1) throw Error("技能修订号须为正整数。");
  const format="LabTwin-skills-v1", skills={}, lines=[format,repo,revision];
  const root=realpathSync(join(project,"assets/skills"));
  for(const task of ["deploy","health","knowledge","migrate","repair","upgrade"]){
    const file=join(root,task,"SKILL.md");
    if(realpathSync(file)!==file) throw Error("技能不能引用外部链接文件。");
    const text=new TextDecoder("utf-8",{fatal:true}).decode(readFileSync(file)).replaceAll("\r\n","\n");
    if(!text.trim() || text.includes("\0") || Buffer.byteLength(text)>32768) throw Error("每份技能应为 1–32768 字节的 UTF-8 文本。");
    skills[task]=text;
    lines.push(task,digest(text));
  }
  const payload=Buffer.from(lines.join("\n")+"\n");
  const sig=sign("sha256",payload,pss(key));
  if(!verify("sha256",payload,pss(createPublicKey(key)),sig))throw Error("签名自检失败。");
  const pack={format,repo,revision,skills,signature:sig.toString("base64url")};
  if(Buffer.byteLength(serialize(pack))>262144)throw Error("技能发布包太大。");
  return pack;
}
function keysDir(raw) {
  const dir=resolve(raw);
  if(!outside(project,dir)) throw Error("请选择项目外的私密目录。");
  mkdirSync(dir,{recursive:true,mode:0o700});
  if(!outside(realpathSync(project),realpathSync(dir))) throw Error("私钥目录不能指向项目内部。");
  return dir;
}
function run([op,first,second,third]) {
  if (op==="test-vector") {
    const {publicKey,privateKey}=gen();
    const source=channel("test-owner/synthetic-bot", publicKey);
    const bytes=Buffer.from(({darwin:"PK",linux:"\x1f\x8b"}[process.platform]??"MZ")+" LabTwin inert cross-platform verifier test","latin1");
    // Only public data ever leaves this process. No test key is persisted.
    process.stdout.write(serialize({source, body:bytes.toString("base64url"),
      packs:[1,2].map(n=>makeSkills(source.repo,n,privateKey)),
      manifest:makeManifest(source.repo,"99.0.0",bytes,privateKey)}));
    return;
  }
  if (op==="init" && first && second) {
    const {publicKey,privateKey}=gen();
    const data=channel(first,publicKey), dir=keysDir(second);
    if(readdirSync(dir).length) throw Error("请选择新的空密钥目录。");
    write(join(dir,"private.pem"),privateKey.export({format:"pem",type:"pkcs8"}));
    write(join(dir,"channel.json"),serialize(data));
    console.log("已生成 private.pem 和 channel.json。仅分发 channel.json。");
    console.log("公钥指纹（SHA-256）",digest(Buffer.from(data.publicKey,"base64url")).toUpperCase());
    return;
  }
  if ((op==="sign"||op==="skills") && first) {
    const dir=keysDir(first);
    const source=JSON.parse(readFileSync(join(dir,"channel.json"),"utf8"));
    const key=createPrivateKey(readFileSync(join(dir,"private.pem")));
    if (channel(source.repo,createPublicKey(key)).publicKey!==source.publicKey)
      throw Error("密钥与渠道公钥不匹配。");
    if(op==="skills"){
      if(!/^[1-9][0-9]*$/.test(second||""))throw Error("请给出正整数技能修订号。");
      const pack=makeSkills(source.repo,Number(second),key);
      let file=resolve(third||join(project,"dist/labrelay-skills.json"));
      if(existsSync(file)&&!file.endsWith(".json"))file=join(file,"labrelay-skills.json");
      mkdirSync(dirname(file),{recursive:true});
      if(!outside(realpathSync(dir),realpathSync(dirname(file))))throw Error("发布文件应位于密钥目录外。");
      write(file,serialize(pack));
      console.log("已签名六份任务技能，修订 "+second+"。仅上传 labrelay-skills.json 至 "+source.repo+" 的最新正式发行。");
      return;
    }
    const version=/^version\s*=\s*"([^"]+)"/m.exec(readFileSync(join(project,"native/Cargo.toml"),"utf8"))?.[1];
    const image=readFileSync(second || join(project,"dist/public/LabTwin.exe"));
    if(image.includes("LT.TeamInvite.v1")||image.includes(".feishu.cn/invite/"))
      throw Error("此 EXE 包含机构邀请，只能内部转发。请签署公开版。");
    const manifest=makeManifest(source.repo,version,image,key);
    const out=resolve(third || join(project,"dist/release"));
    mkdirSync(out,{recursive:true});
    if (!outside(realpathSync(dir),realpathSync(out)) || readdirSync(out).length || existsSync(join(out,"private.pem")))
      throw Error("发布输出应为密钥目录之外的空目录。");
    const {file,feed}=packageOf(image);
    write(join(out,file),image);
    write(join(out,feed),serialize(manifest));
    console.log("离线签名完成。请仅向 "+source.repo+" 的 v"+version+" 发布 "+file+" 和 "+feed+"。");
    return;
  }
  throw Error("用法：node tools/release.mjs init owner/repo <密钥目录> 或 sign <密钥目录> [EXE、ZIP 或 tar.gz] [输出目录] 或 skills <密钥目录> <正整数修订号> [输出文件]");
}
try { run(process.argv.slice(2)); } catch (e) { console.error(e.code || (e instanceof SyntaxError ? "渠道配置格式异常。" : e.message)); process.exitCode=1; }
