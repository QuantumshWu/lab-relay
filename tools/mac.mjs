// Makes LabTwin.app for Apple silicon and Intel, on a Mac: node tools/mac.mjs [output folder]
// There is no Apple developer account behind it. The signature is a local one, so a Mac asks before it opens the app for the first time.
import {execFileSync} from 'node:child_process'
import {createHash} from 'node:crypto'
import {copyFileSync,mkdirSync,readFileSync,rmSync,writeFileSync} from 'node:fs'
import {homedir} from 'node:os'
import {dirname,join,resolve} from 'node:path'
import {fileURLToPath} from 'node:url'
const repo=resolve(dirname(fileURLToPath(import.meta.url)),'..')
process.chdir(repo)
const out=resolve(process.argv[2]||'dist/mac'),work=resolve('build/mac'),app=join(out,'LabTwin.app'),zip=join(out,'LabTwin-macos.zip')
const run=(exe,args,env={})=>execFileSync(exe,args,{stdio:'inherit',env:{...process.env,...env}})
const {version}=JSON.parse(readFileSync('package.json','utf8'))
for(const dir of [app,zip,work])rmSync(dir,{recursive:true,force:true})
for(const dir of [join(app,'Contents/MacOS'),join(app,'Contents/Resources'),join(work,'LabTwin.iconset')])mkdirSync(dir,{recursive:true})
run(process.execPath,['tools/ui.mjs'])
const target=resolve(process.env.CARGO_TARGET_DIR||'build/target'),icon=join(work,'icon.png')
// No name of the account that builds it stays in the program.
const flags=[repo+'=/labtwin',(process.env.CARGO_HOME||join(homedir(),'.cargo'))+'=/cargo',homedir()+'=/builder'].flatMap(s=>['--remap-path-prefix',s]).join('\x1f')
const env={CARGO_TARGET_DIR:target,CARGO_ENCODED_RUSTFLAGS:flags,MACOSX_DEPLOYMENT_TARGET:'14.0',LABTWIN_ICON:icon}
delete process.env.LABTWIN_TEAM_FILE
const kinds=['aarch64-apple-darwin','x86_64-apple-darwin']
const trial=!!process.env.LABTWIN_TRIAL_IMAGE  // Only a debug build takes the image of a trial (image.rs).
for(const kind of kinds)run('cargo',['build','--manifest-path','native/Cargo.toml',...(trial?[]:['--release']),'--locked','--target',kind],env)
run('lipo',['-create',...kinds.map(k=>join(target,k,trial?'debug':'release','lab-relay')),'-output',join(app,'Contents/MacOS/LabTwin')])
writeFileSync(join(app,'Contents/Info.plist'),readFileSync('native/Info.plist','utf8').replaceAll('{{VERSION}}',version))
for(const size of [16,32,128,256,512])for(const scale of [1,2])
  run('sips',['-z',size*scale,size*scale,icon,'--out',join(work,`LabTwin.iconset/icon_${size}x${size}${scale===2?'@2x':''}.png`)].map(String))
run('iconutil',['-c','icns',join(work,'LabTwin.iconset'),'-o',join(app,'Contents/Resources/LabTwin.icns')])
copyFileSync('THIRD-PARTY-NOTICES.txt',join(app,'Contents/Resources/THIRD-PARTY-NOTICES.txt'))
run('xattr',['-cr',app])
run('codesign',['--force','--sign','-','--identifier','io.github.quantumshwu.labtwin',app])
run('codesign',['--verify','--strict','--verbose=2',app])
run('ditto',['-c','-k','--sequesterRsrc','--keepParent',app,zip])
const bytes=readFileSync(zip)
if(bytes.includes('LT.TeamInvite.v1'))throw Error('A private invitation must not be published.')
console.log(`LabTwin ${version} for macOS: ${zip}, ${bytes.length} bytes, SHA-256 ${createHash('sha256').update(bytes).digest('hex')}`)
