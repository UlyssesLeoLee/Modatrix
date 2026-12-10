use anyhow::{bail,ensure,Result};
use serde::Serialize;
#[derive(Debug,Clone)] pub struct Mask { pub width:usize,pub height:usize,pub pixels:Vec<u8> }
#[derive(Debug,Serialize)] pub struct Metrics { pub intersection:u64,pub union:u64,pub iou:f64,pub reference_foreground:u64,pub candidate_foreground:u64,pub differing_pixels:u64 }
pub fn read_pgm(data:&[u8])->Result<Mask>{
 let s=std::str::from_utf8(data)?; let mut it=s.split_whitespace(); ensure!(it.next()==Some("P2"),"only ASCII PGM P2 is supported");
 let w:usize=it.next().ok_or_else(||anyhow::anyhow!("missing width"))?.parse()?; let h:usize=it.next().ok_or_else(||anyhow::anyhow!("missing height"))?.parse()?; let max:u16=it.next().ok_or_else(||anyhow::anyhow!("missing max"))?.parse()?; ensure!(w>0&&h>0&&max>0,"invalid PGM dimensions/range");
 let mut p=Vec::with_capacity(w*h); for v in it { let n:u16=v.parse()?; ensure!(n<=max,"pixel exceeds max value"); p.push(if n>0 {255}else{0}); } ensure!(p.len()==w*h,"pixel count mismatch"); Ok(Mask{width:w,height:h,pixels:p})
}
pub fn compare_masks(a:&Mask,b:&Mask)->Metrics{ let(mut i,mut u,mut af,mut bf,mut d)=(0u64,0u64,0u64,0u64,0u64); for(x,y)in a.pixels.iter().zip(&b.pixels){let(x,y)=(*x>0,*y>0); if x{af+=1} if y{bf+=1} if x&&y{i+=1} if x||y{u+=1} if x!=y{d+=1}} Metrics{intersection:i,union:u,iou:if u==0{1.0}else{i as f64/u as f64},reference_foreground:af,candidate_foreground:bf,differing_pixels:d} }
#[allow(dead_code)] pub fn validate_dimensions(a:&Mask,b:&Mask)->Result<()>{if a.width!=b.width||a.height!=b.height{bail!("dimension mismatch")} Ok(())}
#[cfg(test)] mod tests{use super::*; #[test]fn iou_is_exact(){let a=Mask{width:2,height:2,pixels:vec![255,0,255,0]};let b=Mask{width:2,height:2,pixels:vec![255,255,0,0]};let m=compare_masks(&a,&b);assert!((m.iou-1.0/3.0).abs()<1e-9);assert_eq!(m.differing_pixels,2);} }
