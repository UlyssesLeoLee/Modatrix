use anyhow::{ensure,Result};use serde::Serialize;
pub struct Mask{pub width:usize,pub height:usize,pub pixels:Vec<bool>}
#[derive(Serialize)]pub struct Metrics{pub intersection:u64,pub union:u64,pub iou:f64,pub differing_pixels:u64}
pub fn read_pgm(b:&[u8])->Result<Mask>{let s=std::str::from_utf8(b)?;let mut i=s.split_whitespace();ensure!(i.next()==Some("P2"),"PGM P2 only");let w:usize=i.next().ok_or_else(||anyhow::anyhow!("width"))?.parse()?;let h:usize=i.next().ok_or_else(||anyhow::anyhow!("height"))?.parse()?;let max:u16=i.next().ok_or_else(||anyhow::anyhow!("max"))?.parse()?;ensure!(w>0&&h>0&&max>0,"invalid dimensions");let mut p=vec![];for x in i{let n:u16=x.parse()?;ensure!(n<=max,"pixel out of range");p.push(n>0)}ensure!(p.len()==w*h,"pixel count mismatch");Ok(Mask{width:w,height:h,pixels:p})}
pub fn compare(a:&Mask,b:&Mask)->Metrics{let(mut inter,mut union,mut diff)=(0,0,0);for(x,y)in a.pixels.iter().zip(&b.pixels){if *x&&*y{inter+=1}if *x||*y{union+=1}if x!=y{diff+=1}}Metrics{intersection:inter,union,iou:if union==0{1.0}else{inter as f64/union as f64},differing_pixels:diff}}
#[cfg(test)]]mod tests{}
