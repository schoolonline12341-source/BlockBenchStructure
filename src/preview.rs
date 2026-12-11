use crate::{json::Json, structure::Structure};

pub const MAX_PREVIEW_CELLS: usize = 50_000;
pub const MAX_PREVIEW_FILE_BYTES: usize = 96 * 1024 * 1024;

pub fn render_html(structure: &Structure, mcstructure: &[u8], mcpack: &[u8], mcaddon: &[u8]) -> Result<String, String> {
    let occupied = structure.blocks.iter().filter(|index| structure.palette.get(**index as usize).map(|p| p.name != "minecraft:air" && p.name != "minecraft:cave_air" && p.name != "minecraft:void_air").unwrap_or(false)).count();
    if occupied > MAX_PREVIEW_CELLS {
        return Err(format!("standalone HTML preview is capped at {MAX_PREVIEW_CELLS} visible blocks; this structure has {occupied}. Keep a representative view or request a smaller preview."));
    }
    let mut model = Json::object();
    model.insert("name", Json::String(structure.name.clone()));
    model.insert("size", Json::Array(structure.size.iter().map(|n| Json::Number(*n as f64)).collect()));
    model.insert("palette", Json::Array(structure.palette.iter().map(|p| {
        let mut entry = Json::object();
        entry.insert("name", Json::String(p.name.clone()));
        entry.insert("color", Json::String(block_color(&p.name)));
        entry
    }).collect()));
    let mut index_bytes = Vec::with_capacity(structure.blocks.len() * 4);
    for index in &structure.blocks { index_bytes.extend_from_slice(&index.to_le_bytes()); }
    model.insert("blocks_b64", Json::String(base64(&index_bytes)));
    let mut downloads = Json::object();
    downloads.insert("mcstructure", Json::String(base64(mcstructure)));
    downloads.insert("mcpack", Json::String(base64(mcpack)));
    downloads.insert("mcaddon", Json::String(base64(mcaddon)));
    model.insert("downloads", downloads);
    let model_json = model.stringify().replace('&', "\\u0026").replace('<', "\\u003c").replace('>', "\\u003e");
    let html = TEMPLATE.replace("__MODEL_JSON__", &model_json);
    if html.len() > MAX_PREVIEW_FILE_BYTES {
        return Err(format!("standalone preview would be {} bytes, over the {} MiB safety limit", html.len(), MAX_PREVIEW_FILE_BYTES / (1024 * 1024)));
    }
    Ok(html)
}

fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8;64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out=String::with_capacity(bytes.len().div_ceil(3)*4);
    for chunk in bytes.chunks(3) {
        let a=chunk[0] as u32; let b=chunk.get(1).copied().unwrap_or(0) as u32; let c=chunk.get(2).copied().unwrap_or(0) as u32;
        let n=(a<<16)|(b<<8)|c;
        out.push(TABLE[((n>>18)&63) as usize] as char); out.push(TABLE[((n>>12)&63) as usize] as char);
        out.push(if chunk.len()>1 {TABLE[((n>>6)&63) as usize] as char} else {'='}); out.push(if chunk.len()>2 {TABLE[(n&63) as usize] as char} else {'='});
    }
    out
}
fn block_color(name:&str)->String {
    let n=name.to_ascii_lowercase();
    let rgb=if n.contains("air") {0x9aa4b2}
    else if n.contains("water")||n.contains("ice")||n.contains("prismarine")||n.contains("coral") {0x4e9fc5}
    else if n.contains("lava")||n.contains("magma")||n.contains("nether_brick")||n.contains("red_nether") {0xb74f32}
    else if n.contains("leaves")||n.contains("grass")||n.contains("moss")||n.contains("vine") {0x629b55}
    else if n.contains("wood")||n.contains("log")||n.contains("planks")||n.contains("fence")||n.contains("door")||n.contains("stairs")||n.contains("slab")||n.contains("trapdoor") {0x9a7048}
    else if n.contains("sand")||n.contains(" sandstone")||n.contains("yellow") {0xcbb777}
    else if n.contains("glass") {0x9cced3}
    else if n.contains("gold")||n.contains("copper")||n.contains("honey") {0xc69c4d}
    else if n.contains("dirt")||n.contains("mud")||n.contains("podzol") {0x795b43}
    else if n.contains("stone")||n.contains("brick")||n.contains("deepslate")||n.contains("cobble")||n.contains("andesite")||n.contains("diorite")||n.contains("granite") {0x87898a}
    else if n.contains("wool")||n.contains("concrete")||n.contains("terracotta") {hash_color(&n)}
    else {hash_color(&n)};
    format!("#{rgb:06x}")
}
fn hash_color(s:&str)->u32 { let mut h=2166136261u32;for b in s.bytes(){h=(h^b as u32).wrapping_mul(16777619);}let r=85+(h&0x7f);let g=85+((h>>8)&0x7f);let b=85+((h>>16)&0x7f);(r<<16)|(g<<8)|b }

const TEMPLATE: &str = r##"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<meta name="color-scheme" content="dark">
<title>Bedrock Structure Preview</title>
<style>
:root{color-scheme:dark;--bg:#10141c;--panel:#171e29;--line:#2a3545;--text:#e8edf5;--muted:#9ba9bb;--accent:#79c5a0}*{box-sizing:border-box}body{margin:0;background:var(--bg);color:var(--text);font:14px/1.45 system-ui,-apple-system,Segoe UI,sans-serif}header{display:flex;align-items:center;justify-content:space-between;gap:16px;padding:16px 22px;border-bottom:1px solid var(--line);background:#121923}h1{margin:0;font-size:19px;font-weight:650}header p{margin:3px 0 0;color:var(--muted)}.badge{border:1px solid #335344;border-radius:99px;color:#b4e8ca;padding:5px 10px;white-space:nowrap}.layout{display:grid;grid-template-columns:minmax(0,1fr) 300px;gap:14px;padding:14px;max-width:1500px;margin:auto}.viewer,.sidebar{background:var(--panel);border:1px solid var(--line);border-radius:12px;overflow:hidden}.viewer{min-height:590px;display:flex;flex-direction:column}.canvas-wrap{position:relative;flex:1;min-height:500px;background:radial-gradient(ellipse at 50% 40%,#202a36 0,#151c26 55%,#111720 100%)}canvas{display:block;width:100%;height:100%;min-height:500px;touch-action:none;cursor:grab}canvas:active{cursor:grabbing}.hint{position:absolute;left:14px;bottom:12px;color:#a9b7c7;background:#111923cc;border:1px solid #334052;border-radius:8px;padding:6px 9px;font-size:12px}.toolbar{display:flex;align-items:center;gap:10px;padding:12px 14px;border-top:1px solid var(--line);flex-wrap:wrap}.toolbar label{color:var(--muted);display:flex;align-items:center;gap:8px}.toolbar input[type=range]{width:min(260px,38vw);accent-color:var(--accent)}.toolbar button,.download{background:#253346;border:1px solid #40546b;color:var(--text);border-radius:8px;padding:8px 11px;cursor:pointer;font:inherit}.toolbar button:hover,.download:hover{border-color:var(--accent);background:#2d4054}.sidebar{padding:17px;height:max-content}.sidebar h2{font-size:15px;margin:0 0 12px}.stat{display:flex;justify-content:space-between;gap:12px;padding:7px 0;border-bottom:1px solid #26313f}.stat span:first-child{color:var(--muted)}.downloads{display:grid;gap:9px;margin:15px 0}.download{text-align:center;text-decoration:none;font-weight:600}.note{font-size:12px;color:var(--muted);margin:11px 0 0}.legend{border-top:1px solid var(--line);margin-top:15px;padding-top:13px}.legend-list{display:grid;gap:6px;max-height:250px;overflow:auto}.legend-row{display:flex;align-items:center;gap:8px;color:#cbd5e1;font-size:12px}.swatch{width:13px;height:13px;border:1px solid #ffffff44;border-radius:3px;flex:none}.error{color:#ffb3a7;padding:20px}@media(max-width:850px){.layout{grid-template-columns:1fr}.viewer{min-height:500px}.canvas-wrap,canvas{min-height:390px}.sidebar{height:auto}}
</style>
</head>
<body>
<header><div><h1 id="title">Bedrock Structure</h1><p>Standalone structure preview · no server, port, or external libraries</p></div><div class="badge">Drag to orbit · scroll to zoom</div></header>
<main class="layout"><section class="viewer" aria-label="3D structure preview"><div class="canvas-wrap"><canvas id="view" aria-label="Interactive block structure; drag to rotate"></canvas><div class="hint">Drag to rotate · wheel to zoom · choose a layer below</div></div><div class="toolbar"><label><input id="sliceToggle" type="checkbox"> Show through layer</label><input id="layer" type="range" min="0" value="0" aria-label="Visible maximum layer"><span id="layerLabel"></span><button id="reset" type="button">Reset view</button></div></section>
<aside class="sidebar"><h2>Structure</h2><div class="stat"><span>Size (X × Y × Z)</span><strong id="size"></strong></div><div class="stat"><span>Blocks</span><strong id="blockCount"></strong></div><div class="stat"><span>Block types</span><strong id="typeCount"></strong></div><h2 style="margin-top:18px">Download</h2><div class="downloads"><button class="download" data-file="mcstructure">Download .mcstructure</button><button class="download" data-file="mcpack">Download .mcpack</button><button class="download" data-file="mcaddon">Download .mcaddon</button></div><p class="note">Downloads are embedded in this HTML file. The preview works offline and does not contact a local port.</p><div class="legend"><h2>Palette</h2><div id="legend" class="legend-list"></div></div></aside></main>
<script>
'use strict';
const MODEL=__MODEL_JSON__;
const SIZE=MODEL.size, PALETTE=MODEL.palette, canvas=document.getElementById('view'),ctx=canvas.getContext('2d');
document.getElementById('title').textContent=MODEL.name||'Bedrock Structure';document.title=(MODEL.name||'Bedrock Structure')+' — Preview';document.getElementById('size').textContent=SIZE.join(' × ');
const raw=atob(MODEL.blocks_b64),view=new DataView(Uint8Array.from(raw,c=>c.charCodeAt(0)).buffer),blocks=new Uint32Array(raw.length/4);for(let i=0;i<blocks.length;i++)blocks[i]=view.getUint32(i*4,true);
const isAir=n=>n==='minecraft:air'||n==='minecraft:cave_air'||n==='minecraft:void_air';let used=new Set(),occupied=[];for(let i=0;i<blocks.length;i++){const p=PALETTE[blocks[i]];if(p&&!isAir(p.name)){used.add(blocks[i]);const x=i%SIZE[0],z=Math.floor(i/SIZE[0])%SIZE[2],y=Math.floor(i/(SIZE[0]*SIZE[2]));occupied.push({x,y,z,p:blocks[i]});}}
document.getElementById('blockCount').textContent=occupied.length.toLocaleString();document.getElementById('typeCount').textContent=used.size.toLocaleString();
const legend=document.getElementById('legend');for(const i of [...used].sort((a,b)=>PALETTE[a].name.localeCompare(PALETTE[b].name)).slice(0,40)){const row=document.createElement('div');row.className='legend-row';const sw=document.createElement('span');sw.className='swatch';sw.style.background=PALETTE[i].color;const name=document.createElement('span');name.textContent=PALETTE[i].name;row.append(sw,name);legend.append(row);}if(used.size>40){const more=document.createElement('p');more.className='note';more.textContent=(used.size-40)+' more palette entries';legend.append(more);}
let yaw=-0.72,pitch=0.62,zoom=34,drag=null;const layer=document.getElementById('layer'),toggle=document.getElementById('sliceToggle'),layerLabel=document.getElementById('layerLabel');layer.max=String(Math.max(0,SIZE[1]-1));layer.value=layer.max;function labelLayer(){layerLabel.textContent=toggle.checked?'through Y='+layer.value:'all layers';}layer.addEventListener('input',()=>{labelLayer();draw();});toggle.addEventListener('change',()=>{labelLayer();draw();});labelLayer();
function resize(){const r=canvas.getBoundingClientRect(),dpr=Math.min(devicePixelRatio||1,2);canvas.width=Math.max(1,Math.floor(r.width*dpr));canvas.height=Math.max(1,Math.floor(r.height*dpr));ctx.setTransform(dpr,0,0,dpr,0,0);draw();}new ResizeObserver(resize).observe(canvas);
function project(x,y,z,cx,cy,cz,scale){const dx=x-cx,dy=y-cy,dz=z-cz,co=Math.cos(yaw),si=Math.sin(yaw),rx=dx*co-dz*si,rz=dx*si+dz*co,cp=Math.cos(pitch),sp=Math.sin(pitch),ry=dy*cp-rz*sp,depth=dy*sp+rz*cp;return{x:canvas.clientWidth/2+rx*scale,y:canvas.clientHeight*.58-ry*scale,depth};}
function shade(hex,mul){const n=parseInt(hex.slice(1),16),r=Math.min(255,Math.round(((n>>16)&255)*mul)),g=Math.min(255,Math.round(((n>>8)&255)*mul)),b=Math.min(255,Math.round((n&255)*mul));return `rgb(${r},${g},${b})`;}
function draw(){if(!ctx||!canvas.clientWidth)return;const W=canvas.clientWidth,H=canvas.clientHeight;ctx.clearRect(0,0,W,H);ctx.fillStyle='#111720';ctx.fillRect(0,0,W,H);const maxY=toggle.checked?Number(layer.value):SIZE[1]-1,scale=zoom*Math.min(W/520,H/440);const cx=SIZE[0]/2,cy=SIZE[1]/2,cz=SIZE[2]/2;const cells=occupied.filter(b=>b.y<=maxY).map(b=>({...b,depth:project(b.x+.5,b.y+.5,b.z+.5,cx,cy,cz,scale).depth})).sort((a,b)=>a.depth-b.depth);
for(const b of cells){const x=b.x,y=b.y,z=b.z;const pts=[[x,y,z],[x+1,y,z],[x+1,y,z+1],[x,y,z+1],[x,y+1,z],[x+1,y+1,z],[x+1,y+1,z+1],[x,y+1,z+1]].map(p=>project(p[0],p[1],p[2],cx,cy,cz,scale));const color=PALETTE[b.p].color;const faces=[[[4,5,6,7],1.08],[[1,2,6,5],.78],[[3,2,6,7],.88],[[0,1,5,4],.62],[[0,3,7,4],.72]];for(const [ids,light] of faces){ctx.beginPath();ctx.moveTo(pts[ids[0]].x,pts[ids[0]].y);for(let j=1;j<ids.length;j++)ctx.lineTo(pts[ids[j]].x,pts[ids[j]].y);ctx.closePath();ctx.fillStyle=shade(color,light);ctx.fill();ctx.strokeStyle='#11182088';ctx.lineWidth=.6;ctx.stroke();}}
if(!cells.length){ctx.fillStyle='#b6c4d5';ctx.textAlign='center';ctx.font='16px system-ui';ctx.fillText('No blocks on this layer',W/2,H/2);}}
canvas.addEventListener('pointerdown',e=>{drag={x:e.clientX,y:e.clientY};canvas.setPointerCapture(e.pointerId);});canvas.addEventListener('pointermove',e=>{if(!drag)return;yaw+=(e.clientX-drag.x)*.009;pitch=Math.max(-.25,Math.min(1.25,pitch+(e.clientY-drag.y)*.006));drag={x:e.clientX,y:e.clientY};draw();});canvas.addEventListener('pointerup',()=>drag=null);canvas.addEventListener('pointercancel',()=>drag=null);canvas.addEventListener('wheel',e=>{e.preventDefault();zoom=Math.max(8,Math.min(110,zoom*(e.deltaY<0?1.1:.9)));draw();},{passive:false});document.getElementById('reset').addEventListener('click',()=>{yaw=-.72;pitch=.62;zoom=34;draw();});
function download(key,name,mime){const b64=MODEL.downloads[key],bin=atob(b64),chunk=1<<16,parts=[];for(let i=0;i<bin.length;i+=chunk){const part=bin.slice(i,i+chunk),bytes=new Uint8Array(part.length);for(let j=0;j<part.length;j++)bytes[j]=part.charCodeAt(j);parts.push(bytes);}const blob=new Blob(parts,{type:mime}),url=URL.createObjectURL(blob),a=document.createElement('a');a.href=url;a.download=name;a.click();setTimeout(()=>URL.revokeObjectURL(url),2000);}
const stem=(MODEL.name||'bedrock-structure').toLowerCase().replace(/[^a-z0-9_-]+/g,'-').replace(/^-+|-+$/g,'')||'bedrock-structure';document.querySelectorAll('[data-file]').forEach(btn=>btn.addEventListener('click',()=>{const kind=btn.dataset.file;const mime=kind==='mcstructure'?'application/octet-stream':'application/zip';download(kind,stem+'.'+kind,mime);}));resize();
</script>
</body>
</html>
"##;

#[cfg(test)] mod tests {
    use super::*;
    #[test] fn standalone_page_embeds_downloads_without_urls(){let s=Structure::new("x".into(),"Tiny <keep>".into(),[1,1,1]).unwrap();let html=render_html(&s,b"nbt",b"pack",b"addon").unwrap();assert!(html.contains("Download .mcaddon"));assert!(html.contains("Drag to rotate"));assert!(html.contains("blocks_b64"));assert!(html.contains("\\u003ckeep\\u003e"));assert!(!html.contains("localhost"));}
    #[test] fn base64_encodes_padding(){assert_eq!(base64(b"f"),"Zg==");assert_eq!(base64(b"fo"),"Zm8=");assert_eq!(base64(b"foo"),"Zm9v");}
}
