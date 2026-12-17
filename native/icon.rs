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
    let pt=[(7.,17.),(12.,17.),(14.,12.),(18.,22.),(20.,17.),(25.,17.)];
    for y in (0..n).rev(){
        for x in 0..n{
            let x=(x as f32+0.5)*32./n as f32;let y=(y as f32+0.5)*32./n as f32;
            let mut color=if (x-x.clamp(5.,27.)).powi(2)+(y-y.clamp(10.,23.)).powi(2)<=9.
                ||(x>6.5&&x<14.&&y>25.&&y<36.-0.8*x)||((x-16.).powi(2)+(y-3.3).powi(2)<7.)
                ||((x-16.).abs()<1.&&y>3.&&y<8.){0xff2f6fb0}else{0};
            for pair in pt.windows(2){
                let ((u,v),(a,b))=(pair[0],pair[1]);
                let dx=a-u;let dy=b-v;
                let t=(((x-u)*dx+(y-v)*dy)/(dx*dx+dy*dy)).clamp(0.,1.);
                if (x-u-t*dx).powi(2)+(y-v-t*dy).powi(2)<=1.25 {color=0xffffffff;}
            }
            dword(&mut b,color)
        }
    }
    b.resize(b.len()+((n+31)/32*4*n) as usize,0);b
}
pub fn emit(path:&std::path::Path){
    let mut r=Vec::new();res(&mut r,0,0,&[]);
    let mut g=vec![0,0,1,0,6,0];
    for (i,n) in [16,24,32,48,64,128].into_iter().enumerate(){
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

