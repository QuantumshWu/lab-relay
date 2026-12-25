// Draw the icon at build time: as a Windows resource, without a separate resource compiler, or as a picture for the Mac.
fn word(b:&mut Vec<u8>,v:u16){b.extend_from_slice(&v.to_le_bytes())}
fn dword(b:&mut Vec<u8>,v:u32){b.extend_from_slice(&v.to_le_bytes())}
fn res(b:&mut Vec<u8>,kind:u16,id:u16,data:&[u8]){
    dword(b,data.len() as u32); dword(b,32);
    for v in [0xffff,kind,0xffff,id,0,0,if id==0{0}else{0x1030},0,0,0,0,0]{word(b,v)}
    b.extend_from_slice(data);
    while !b.len().is_multiple_of(4){b.push(0)}
}
/// Two interlocking halves of the LabTwin mark, on a field of 32 x 32.
fn mark(px:f64,py:f64)->Option<(u32,u32,u32)>{
    let poly=[(2.,8.),(12.,2.),(22.,8.),(22.,14.),(12.,8.),(7.,11.),(7.,21.),(12.,24.),(17.,21.),(17.,27.),(12.,30.),(2.,24.)];
    let inside=|x:f64,y:f64|{
        let mut hit=false;
        for i in 0..poly.len(){
            let (a,c)=poly[i];let (e,f)=poly[(i+1)%poly.len()];
            if (c>y)!=(f>y)&&x<(e-a)*(y-c)/(f-c)+a{hit=!hit}
        }
        hit
    };
    if inside(32.-px,32.-py){Some((5,150,145))}else if inside(px,py){Some((24,86,177))}else{None}
}
/// One dot of a picture with n x n dots, supersampled: blue, green, red and how much of it is covered.
fn dot(n:i32,x:i32,y:i32,paint:&dyn Fn(f64,f64)->Option<(u32,u32,u32)>)->[u8;4]{
    let (mut k,mut r,mut g,mut blue)=(0u32,0u32,0u32,0u32);
    for j in 0..4{for i in 0..4{
        let px=(x as f64+(i as f64+0.5)/4.)*32./n as f64;
        let py=(y as f64+(j as f64+0.5)/4.)*32./n as f64;
        let Some(rgb)=paint(px,py)else{continue};
        k+=1;r+=rgb.0;g+=rgb.1;blue+=rgb.2;
    }}
    if k==0{[0;4]}else{[blue/k,g/k,r/k,k*255/16].map(|v|v as u8)}
}
fn icon(n:i32)->Vec<u8>{
    let mut b=Vec::new();
    for d in [40,n,n*2,0x200001,0,4*n*n,0,0,0,0]{dword(&mut b,d as u32)}
    for y in (0..n).rev(){for x in 0..n{b.extend(dot(n,x,y,&mark))}}
    b.resize(b.len()+((n+31)/32*4*n) as usize,0);b
}
// Standard Win32 VERSIONINFO, using the same version as the updater and UI.
fn version_info()->Vec<u8>{
    fn align(b:&mut Vec<u8>){while !b.len().is_multiple_of(4){b.push(0)}}
    fn utf16(s:&str)->Vec<u8>{
        s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
    }
    fn block(name:&str,string:bool,value:&[u8],children:&[Vec<u8>])->Vec<u8>{
        let mut bytes=Vec::new();
        word(&mut bytes,0);
        word(&mut bytes,if string{(value.len()/2) as u16}else{value.len() as u16});
        word(&mut bytes,u16::from(string));
        bytes.extend(utf16(name));
        align(&mut bytes);
        bytes.extend_from_slice(value);
        for child in children{align(&mut bytes);bytes.extend_from_slice(child);}
        let len=u16::try_from(bytes.len()).expect("version resource too large");
        bytes[..2].copy_from_slice(&len.to_le_bytes());
        bytes
    }
    let version=env!("CARGO_PKG_VERSION");
    let major=env!("CARGO_PKG_VERSION_MAJOR").parse::<u16>().unwrap() as u32;
    let minor=env!("CARGO_PKG_VERSION_MINOR").parse::<u16>().unwrap() as u32;
    let patch=env!("CARGO_PKG_VERSION_PATCH").parse::<u16>().unwrap() as u32;
    let high=(major<<16)|minor;
    let low=patch<<16;
    let mut fixed=Vec::new();
    for n in [0xFEEF04BD,0x10000,high,low,high,low,0x3f,0,0x40004,1,0,0,0]{dword(&mut fixed,n)}
    let filename=format!("LabTwin-{version}.exe");
    let fields=[("ProductName","LabTwin"),("FileDescription","LabTwin"),
        ("OriginalFilename",filename.as_str()),("InternalName","LabTwin"),
        ("FileVersion",version),("ProductVersion",version)]
        .map(|(name,value)|block(name,true,&utf16(value),&[]));
    let table=block("040904B0",true,&[],&fields);
    let strings=block("StringFileInfo",true,&[],&[table]);
    let language=block("Translation",false,&[0x09,0x04,0xb0,0x04],&[]);
    let vars=block("VarFileInfo",true,&[],&[language]);
    block("VS_VERSION_INFO",false,&fixed,&[strings,vars])
}
pub fn emit(path:&std::path::Path){
    let mut r=Vec::new();res(&mut r,0,0,&[]);
    let mut g=vec![0,0,1,0,7,0];
    for (i,n) in [16,24,32,48,64,128,256].into_iter().enumerate(){
        let b=icon(n);
        let id=i as u16+1;
        res(&mut r,3,id,&b);
        g.extend_from_slice(&[n as u8,n as u8,0,0,1,0,32,0]);dword(&mut g,b.len() as u32);word(&mut g,id);
    }
    res(&mut r,14,1,&g);
    res(&mut r,16,1,&version_info());
    res(&mut r,24,1,include_bytes!("launch.manifest"));
    println!("cargo:rerun-if-changed=launch.manifest");
    std::fs::write(path,r).unwrap();
    println!("cargo:rustc-link-arg={}",path.display());
}
/// The mark on the white tile that every app has in the Dock, as a PNG with 1024 x 1024 dots.
pub fn png(path:&std::path::Path){
    let n=1024;
    // Apple's grid: a tile of 824 with corners of 185, and the mark in its middle.
    let tile=|px:f64,py:f64|{
        let edge=|v:f64|((v-16.).abs()-(12.875-5.78)).max(0.);
        if edge(px).hypot(edge(py))>5.78{return None}
        let on=|v:f64|(v-16.)/0.56+16.;
        mark(on(px),on(py)).or(Some((255,255,255)))
    };
    let mut raw=Vec::new();
    for y in 0..n{raw.push(0);for x in 0..n{let [b,g,r,a]=dot(n,x,y,&tile);raw.extend([r,g,b,a])}}
    let (mut a,mut b)=(1u32,0u32);
    for v in &raw{a=(a+*v as u32)%65521;b=(b+a)%65521}
    // Deflate without compression. sips packs it later.
    let mut data=vec![0x78,1];
    let mut parts=raw.chunks(65535).peekable();
    while let Some(part)=parts.next(){
        data.push(u8::from(parts.peek().is_none()));
        for v in [part.len() as u16,!(part.len() as u16)]{word(&mut data,v)}
        data.extend_from_slice(part);
    }
    data.extend((b<<16|a).to_be_bytes());
    let mut out=b"\x89PNG\r\n\x1a\n".to_vec();
    let size=(n as u32).to_be_bytes();
    for (name,body) in [(b"IHDR",[&size[..],&size,&[8,6,0,0,0]].concat()),(b"IDAT",data),(b"IEND",vec![])]{
        let text=[&name[..],&body].concat();
        let mut sum=!0u32;
        for v in &text{sum^=*v as u32;for _ in 0..8{sum=if sum&1==1{sum>>1^0xedb88320}else{sum>>1}}}
        out.extend((body.len() as u32).to_be_bytes());out.extend(text);out.extend((!sum).to_be_bytes());
    }
    std::fs::write(path,out).unwrap();
}
