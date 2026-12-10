use anyhow::Result;
use serde_json::{json,Value};
use std::io::{self,BufRead,Write};
fn response(id:Value,result:Value)->Value{json!({"jsonrpc":"2.0","id":id,"result":result})}
fn error(id:Value,code:i64,message:&str)->Value{json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})}
fn handle(v:Value)->Value{let id=v.get("id").cloned().unwrap_or(Value::Null); let method=v.get("method").and_then(Value::as_str).unwrap_or(""); match method{
 "initialize"=>response(id,json!({"protocolVersion":"2024-11-05","capabilities":{"tools":{}},"serverInfo":{"name":"modatrix","version":env!("CARGO_PKG_VERSION")}})),
 "notifications/initialized"=>Value::Null,
 "tools/list"=>response(id,json!({"tools":[{"name":"modatrix_status","description":"Return MODATRIX engine capabilities and current implementation boundaries.","inputSchema":{"type":"object","properties":{},"additionalProperties":false}}]})),
 "tools/call"=>{let name=v.pointer("/params/name").and_then(Value::as_str).unwrap_or(""); if name=="modatrix_status"{response(id,json!({"content":[{"type":"text","text":"MODATRIX Rust engine online. Implemented: GLB container validation, PGM binary-mask IoU, MCP stdio. Not yet implemented: calibrated 3D rendering, arbitrary GLB mesh editing, ChatGPT hosted app registration."}]}))}else{error(id,-32602,"unknown tool")}},
 "ping"=>response(id,json!({})),
 _=>error(id,-32601,"method not found")}}
pub fn serve()->Result<()>{let stdin=io::stdin();let mut out=io::stdout().lock();for line in stdin.lock().lines(){let line=line?;if line.trim().is_empty(){continue} let parsed:Value=match serde_json::from_str(&line){Ok(v)=>v,Err(_)=>{let e=error(Value::Null,-32700,"parse error");writeln!(out,"{}",e)?;out.flush()?;continue}};let r=handle(parsed);if !r.is_null(){writeln!(out,"{}",r)?;out.flush()?;}}Ok(())}
#[cfg(test)]mod tests{use super::*;#[test]fn initialize_has_server_info(){let r=handle(json!({"jsonrpc":"2.0","id":1,"method":"initialize"}));assert_eq!(r["result"]["serverInfo"]["name"],"modatrix");}#[test]fn lists_tool(){let r=handle(json!({"id":2,"method":"tools/list"}));assert_eq!(r["result"]["tools"][0]["name"],"modatrix_status");}}
