// Makes the archive for a Linux server, on Ubuntu 22.04 x64: node tools/linux.mjs [output folder]
// It runs on every system whose glibc is not older than that of the one that makes it.
import {execFileSync} from 'node:child_process'
import {createHash} from 'node:crypto'
import {copyFileSync,mkdirSync,readFileSync,rmSync} from 'node:fs'
import {homedir} from 'node:os'
import {dirname,join,resolve} from 'node:path'
import {fileURLToPath} from 'node:url'
const repo=resolve(dirname(fileURLToPath(import.meta.url)),'..')
process.chdir(repo)
const out=resolve(process.argv[2]||'dist/linux'),work=resolve('build/linux'),pack=join(out,'LabTwin-linux-x64.tar.gz')
const run=(exe,args,env={})=>execFileSync(exe,args,{stdio:'inherit',env:{...process.env,...env}})
const {version}=JSON.parse(readFileSync('package.json','utf8'))
for(const path of [pack,work])rmSync(path,{recursive:true,force:true})
for(const dir of [out,work])mkdirSync(dir,{recursive:true})
run(process.execPath,['tools/ui.mjs'])
const target=resolve(process.env.CARGO_TARGET_DIR||'build/target')
// No name of the account that builds it stays in the program.
const flags=[repo+'=/labtwin',(process.env.CARGO_HOME||join(homedir(),'.cargo'))+'=/cargo',homedir()+'=/builder'].flatMap(s=>['--remap-path-prefix',s]).join('\x1f')
delete process.env.LABTWIN_TEAM_FILE
const trial=!!process.env.LABTWIN_TRIAL_IMAGE  // Only a debug build takes the image of a trial (image.rs).
run('cargo',['build','--manifest-path','native/Cargo.toml',...(trial?[]:['--release']),'--locked'],{CARGO_TARGET_DIR:target,CARGO_ENCODED_RUSTFLAGS:flags})
copyFileSync(join(target,trial?'debug':'release','lab-relay'),join(work,'LabTwin'))
copyFileSync('assets/linux/labtwin.service',join(work,'labtwin.service'))
copyFileSync('THIRD-PARTY-NOTICES.txt',join(work,'THIRD-PARTY-NOTICES.txt'))
if(readFileSync(join(work,'LabTwin')).includes('LT.TeamInvite.v1'))throw Error('A private invitation must not be published.')
run('chmod',['755',join(work,'LabTwin')])
run('tar',['--create','--gzip','--owner=0','--group=0','--numeric-owner','--file',pack,'--directory',work,'LabTwin','labtwin.service','THIRD-PARTY-NOTICES.txt'])
const bytes=readFileSync(pack)
console.log(`LabTwin ${version} for Linux: ${pack}, ${bytes.length} bytes, SHA-256 ${createHash('sha256').update(bytes).digest('hex')}`)
