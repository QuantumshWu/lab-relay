// Generate the Windows icon at build time, without a separate resource compiler.
fn word(b:&mut Vec<u8>,v:u16){b.extend_from_slice(&v.to_le_bytes())}
fn dword(b:&mut Vec<u8>,v:u32){b.extend_from_slice(&v.to_le_bytes())}
fn res(b:&mut Vec<u8>,kind:u16,id:u16,data:&[u8]){
    dword(b,data.len() as u32); dword(b,32);
    for v in [0xffff,kind,0xffff,id,0,0,if id==0{0}else{0x1030},0,0,0,0,0]{word(b,v)}
    b.extend_from_slice(data);
    while !b.len().is_multiple_of(4){b.push(0)}
}
fn icon(n:i32)->Vec<u8>{
    let mut b=Vec::new();
    for d in [40,n,n*2,0x200001,0,4*n*n,0,0,0,0]{dword(&mut b,d as u32)}
    // Two interlocking halves of the LabTwin mark, supersampled for the taskbar.
    let poly=[(2.,8.),(12.,2.),(22.,8.),(22.,14.),(12.,8.),(7.,11.),(7.,21.),(12.,24.),(17.,21.),(17.,27.),(12.,30.),(2.,24.)];
    let inside=|x:f64,y:f64|{
        let mut hit=false;
        for i in 0..poly.len(){
            let (a,c)=poly[i];let (e,f)=poly[(i+1)%poly.len()];
            if (c>y)!=(f>y)&&x<(e-a)*(y-c)/(f-c)+a{hit=!hit}
        }
        hit
    };
    for y in (0..n).rev(){for x in 0..n{
        let (mut k,mut r,mut g,mut blue)=(0u32,0u32,0u32,0u32);
        for j in 0..4{for i in 0..4{
            let px=(x as f64+(i as f64+0.5)/4.)*32./n as f64;
            let py=(y as f64+(j as f64+0.5)/4.)*32./n as f64;
            let rgb=if inside(32.-px,32.-py){(5,150,145)}else if inside(px,py){(24,86,177)}else{continue};
            k+=1;r+=rgb.0;g+=rgb.1;blue+=rgb.2;
        }}
        dword(&mut b,if k==0{0}else{((k*255/16)<<24)|((r/k)<<16)|((g/k)<<8)|(blue/k)});
    }}
    b.resize(b.len()+((n+31)/32*4*n) as usize,0);b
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
    res(&mut r,24,1,include_bytes!("launch.manifest"));
    println!("cargo:rerun-if-changed=launch.manifest");
    std::fs::write(path,r).unwrap();
    println!("cargo:rustc-link-arg={}",path.display());
}
