use anyhow::{bail, ensure, Result};
use serde::Serialize;
use sha2::{Digest,Sha256};
#[derive(Debug,Serialize)]
pub struct GlbReport { pub valid: bool, pub version: u32, pub declared_length: u32, pub actual_length: usize, pub chunks: usize, pub sha256: String }
pub fn validate(data:&[u8])->Result<GlbReport>{
    ensure!(data.len()>=12,"GLB header truncated");
    ensure!(&data[0..4]==b"glTF","invalid GLB magic");
    let version=u32::from_le_bytes(data[4..8].try_into()?);
    ensure!(version==2,"unsupported GLB version: {version}");
    let declared=u32::from_le_bytes(data[8..12].try_into()?);
    ensure!(declared as usize==data.len(),"GLB declared length mismatch");
    let mut offset=12usize; let mut chunks=0usize; let mut first=true;
    while offset<data.len(){
        ensure!(offset+8<=data.len(),"truncated chunk header");
        let len=u32::from_le_bytes(data[offset..offset+4].try_into()?) as usize;
        let kind=u32::from_le_bytes(data[offset+4..offset+8].try_into()?);
        offset+=8; ensure!(offset+len<=data.len(),"chunk exceeds file bounds");
        if first { ensure!(kind==0x4E4F534A,"first GLB chunk must be JSON"); first=false; }
        offset+=len; chunks+=1;
    }
    if chunks==0 { bail!("GLB has no chunks"); }
    let hash=hex::encode(Sha256::digest(data));
    Ok(GlbReport{valid:true,version,declared_length:declared,actual_length:data.len(),chunks,sha256:hash})
}
#[cfg(test)] mod tests { use super::*; #[test] fn validates_minimal_glb(){ let mut b=Vec::new(); b.extend_from_slice(b"glTF"); b.extend_from_slice(&2u32.to_le_bytes()); b.extend_from_slice(&20u32.to_le_bytes()); b.extend_from_slice(&4u32.to_le_bytes()); b.extend_from_slice(&0x4E4F534Au32.to_le_bytes()); b.extend_from_slice(b"{}  "); assert!(validate(&b).unwrap().valid); } #[test] fn rejects_bad_magic(){assert!(validate(b"nope").is_err());} }
