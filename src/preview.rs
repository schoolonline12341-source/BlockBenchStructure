use crate::{json::Json, structure::Structure};

pub const MAX_PREVIEW_CELLS: usize = 50_000;
pub const MAX_PREVIEW_PALETTE_TYPES: usize = 256;
pub const MAX_PREVIEW_FILE_BYTES: usize = 96 * 1024 * 1024;

pub fn render_html(
    structure: &Structure,
    mcstructure: &[u8],
    mcpack: &[u8],
    mcaddon: &[u8],
) -> Result<String, String> {
    let mut used = vec![false; structure.palette.len()];
    for index in &structure.blocks {
        let slot = used
            .get_mut(*index as usize)
            .ok_or_else(|| format!("block palette index {index} is invalid"))?;
        *slot = true;
    }
    let used_indices: Vec<usize> = used
        .iter()
        .enumerate()
        .filter_map(|(i, is_used)| if *is_used { Some(i) } else { None })
        .collect();
    if used_indices.len() > MAX_PREVIEW_PALETTE_TYPES {
        return Err(format!("standalone textured preview is capped at {MAX_PREVIEW_PALETTE_TYPES} used block types; this structure uses {}",used_indices.len()));
    }
    let mut remap = vec![0u32; structure.palette.len()];
    let mut palette = Vec::with_capacity(used_indices.len());
    for (new_index, old_index) in used_indices.iter().copied().enumerate() {
        remap[old_index] = new_index as u32;
        let entry = &structure.palette[old_index];
        let mut item = Json::object();
        item.insert("name", Json::String(entry.name.clone()));
        item.insert("color", Json::String(block_color(&entry.name)));
        palette.push(item);
    }
    let occupied = structure
        .blocks
        .iter()
        .filter(|index| {
            structure
                .palette
                .get(**index as usize)
                .map(|p| !is_air(&p.name))
                .unwrap_or(false)
        })
        .count();
    if occupied > MAX_PREVIEW_CELLS {
        return Err(format!("standalone GPU preview is capped at {MAX_PREVIEW_CELLS} visible blocks; this structure has {occupied}. Request a smaller or simplified preview."));
    }
    let mut model = Json::object();
    model.insert("name", Json::String(structure.name.clone()));
    model.insert(
        "size",
        Json::Array(
            structure
                .size
                .iter()
                .map(|n| Json::Number(*n as f64))
                .collect(),
        ),
    );
    model.insert("palette", Json::Array(palette));
    let mut index_bytes = Vec::with_capacity(structure.blocks.len() * 4);
    for index in &structure.blocks {
        index_bytes.extend_from_slice(&remap[*index as usize].to_le_bytes());
    }
    model.insert("blocks_b64", Json::String(base64(&index_bytes)));
    let mut downloads = Json::object();
    downloads.insert("mcstructure", Json::String(base64(mcstructure)));
    downloads.insert("mcpack", Json::String(base64(mcpack)));
    downloads.insert("mcaddon", Json::String(base64(mcaddon)));
    model.insert("downloads", downloads);
    let model_json = model
        .stringify()
        .replace('&', "\\u0026")
        .replace('<', "\\u003c")
        .replace('>', "\\u003e");
    let html = TEMPLATE.replace("__MODEL_JSON__", &model_json);
    if html.len() > MAX_PREVIEW_FILE_BYTES {
        return Err(format!(
            "standalone preview would be {} bytes, over the {} MiB safety limit",
            html.len(),
            MAX_PREVIEW_FILE_BYTES / (1024 * 1024)
        ));
    }
    Ok(html)
}
fn is_air(name: &str) -> bool {
    name == "minecraft:air" || name == "minecraft:cave_air" || name == "minecraft:void_air"
}
fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let a = chunk[0] as u32;
        let b = chunk.get(1).copied().unwrap_or(0) as u32;
        let c = chunk.get(2).copied().unwrap_or(0) as u32;
        let n = (a << 16) | (b << 8) | c;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}
fn block_color(name: &str) -> String {
    let n = name.to_ascii_lowercase();
    let rgb = if is_air(&n) {
        0x9aa4b2
    } else if n.contains("water")
        || n.contains("ice")
        || n.contains("prismarine")
        || n.contains("coral")
    {
        0x4e9fc5
    } else if n.contains("lava")
        || n.contains("magma")
        || n.contains("nether_brick")
        || n.contains("red_nether")
    {
        0xb74f32
    } else if n.contains("leaves")
        || n.contains("grass")
        || n.contains("moss")
        || n.contains("vine")
    {
        0x629b55
    } else if n.contains("wood")
        || n.contains("log")
        || n.contains("planks")
        || n.contains("fence")
        || n.contains("door")
        || n.contains("stairs")
        || n.contains("slab")
        || n.contains("trapdoor")
    {
        0x9a7048
    } else if n.contains("sand") || n.contains("sandstone") || n.contains("yellow") {
        0xcbb777
    } else if n.contains("glass") {
        0x9cced3
    } else if n.contains("gold") || n.contains("copper") || n.contains("honey") {
        0xc69c4d
    } else if n.contains("dirt") || n.contains("mud") || n.contains("podzol") {
        0x795b43
    } else if n.contains("stone")
        || n.contains("brick")
        || n.contains("deepslate")
        || n.contains("cobble")
        || n.contains("andesite")
        || n.contains("diorite")
        || n.contains("granite")
    {
        0x87898a
    } else {
        hash_color(&n)
    };
    format!("#{rgb:06x}")
}
fn hash_color(s: &str) -> u32 {
    let mut h = 2166136261u32;
    for b in s.bytes() {
        h = (h ^ b as u32).wrapping_mul(16777619);
    }
    let r = 85 + (h & 0x7f);
    let g = 85 + ((h >> 8) & 0x7f);
    let b = 85 + ((h >> 16) & 0x7f);
    (r << 16) | (g << 8) | b
}

const TEMPLATE: &str = r##"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><meta name="color-scheme" content="dark"><title>Bedrock Structure Texture Preview</title>
<style>
:root{color-scheme:dark;--bg:#10141c;--panel:#171e29;--line:#2a3545;--text:#e8edf5;--muted:#9ba9bb;--accent:#79c5a0}*{box-sizing:border-box}body{margin:0;background:var(--bg);color:var(--text);font:14px/1.45 system-ui,-apple-system,Segoe UI,sans-serif}header{display:flex;align-items:center;justify-content:space-between;gap:16px;padding:16px 22px;border-bottom:1px solid var(--line);background:#121923}h1{margin:0;font-size:19px;font-weight:650}header p{margin:3px 0 0;color:var(--muted)}.badge{border:1px solid #335344;border-radius:99px;color:#b4e8ca;padding:5px 10px;white-space:nowrap}.layout{display:grid;grid-template-columns:minmax(0,1fr) 300px;gap:14px;padding:14px;max-width:1500px;margin:auto}.viewer,.sidebar{background:var(--panel);border:1px solid var(--line);border-radius:12px;overflow:hidden}.viewer{min-height:590px;display:flex;flex-direction:column}.canvas-wrap{position:relative;flex:1;min-height:500px;background:radial-gradient(ellipse at 50% 40%,#202a36 0,#151c26 55%,#111720 100%)}canvas{display:block;width:100%;height:100%;min-height:500px;touch-action:none;cursor:grab}canvas:active{cursor:grabbing}.hint{position:absolute;left:14px;bottom:12px;color:#a9b7c7;background:#111923cc;border:1px solid #334052;border-radius:8px;padding:6px 9px;font-size:12px}.toolbar{display:flex;align-items:center;gap:10px;padding:12px 14px;border-top:1px solid var(--line);flex-wrap:wrap}.toolbar label{color:var(--muted);display:flex;align-items:center;gap:8px}.toolbar input[type=range]{width:min(260px,38vw);accent-color:var(--accent)}.toolbar button,.download{background:#253346;border:1px solid #40546b;color:var(--text);border-radius:8px;padding:8px 11px;cursor:pointer;font:inherit}.toolbar button:hover,.download:hover{border-color:var(--accent);background:#2d4054}.sidebar{padding:17px;height:max-content}.sidebar h2{font-size:15px;margin:0 0 12px}.stat{display:flex;justify-content:space-between;gap:12px;padding:7px 0;border-bottom:1px solid #26313f}.stat span:first-child{color:var(--muted)}.downloads{display:grid;gap:9px;margin:15px 0}.download{text-align:center;text-decoration:none;font-weight:600}.note{font-size:12px;color:var(--muted);margin:11px 0 0}.legend{border-top:1px solid var(--line);margin-top:15px;padding-top:13px}.legend-list{display:grid;gap:6px;max-height:250px;overflow:auto}.legend-row{display:flex;align-items:center;gap:8px;color:#cbd5e1;font-size:12px}.swatch{width:13px;height:13px;border:1px solid #ffffff44;border-radius:3px;flex:none}.error{color:#ffb3a7;padding:20px}@media(max-width:850px){.layout{grid-template-columns:1fr}.viewer{min-height:500px}.canvas-wrap,canvas{min-height:390px}}
</style></head><body>
<header><div><h1 id="title">Bedrock Structure</h1><p>Standalone texture preview · procedural pixel textures · GPU-instanced · no server or external assets</p></div><div class="badge">Drag to orbit · scroll to zoom</div></header>
<main class="layout"><section class="viewer" aria-label="Textured 3D structure preview"><div class="canvas-wrap"><canvas id="view" aria-label="Interactive textured block structure; drag to rotate"></canvas><div class="hint">Drag to rotate · wheel to zoom · choose a layer below</div></div><div class="toolbar"><label><input id="sliceToggle" type="checkbox"> Show through layer</label><input id="layer" type="range" min="0" value="0" aria-label="Visible maximum layer"><span id="layerLabel"></span><button id="reset" type="button">Reset view</button></div></section>
<aside class="sidebar"><h2>Structure</h2><div class="stat"><span>Size (X × Y × Z)</span><strong id="size"></strong></div><div class="stat"><span>Blocks</span><strong id="blockCount"></strong></div><div class="stat"><span>Block types</span><strong id="typeCount"></strong></div><h2 style="margin-top:18px">Download</h2><div class="downloads"><button class="download" data-file="mcstructure">Download .mcstructure</button><button class="download" data-file="mcpack">Download .mcpack</button><button class="download" data-file="mcaddon">Download .mcaddon</button></div><p class="note">Files are embedded in this HTML. Downloads work offline. Textures are generated from block names and colors; they are not Mojang's official texture assets.</p><div class="legend"><h2>Palette</h2><div id="legend" class="legend-list"></div></div></aside></main>
<script>
'use strict';
const MODEL=__MODEL_JSON__,SIZE=MODEL.size,PALETTE=MODEL.palette,canvas=document.getElementById('view');
document.getElementById('title').textContent=MODEL.name||'Bedrock Structure';document.title=(MODEL.name||'Bedrock Structure')+' — Texture Preview';document.getElementById('size').textContent=SIZE.join(' × ');
const raw=atob(MODEL.blocks_b64),rawBytes=Uint8Array.from(raw,c=>c.charCodeAt(0)),rawView=new DataView(rawBytes.buffer),blocks=new Uint32Array(raw.length/4);for(let i=0;i<blocks.length;i++)blocks[i]=rawView.getUint32(i*4,true);
const isAir=n=>n==='minecraft:air'||n==='minecraft:cave_air'||n==='minecraft:void_air';let used=new Set(),occupied=[];for(let i=0;i<blocks.length;i++){const p=PALETTE[blocks[i]];if(p&&!isAir(p.name)){used.add(blocks[i]);occupied.push({x:i%SIZE[0],y:Math.floor(i/(SIZE[0]*SIZE[2])),z:Math.floor(i/SIZE[0])%SIZE[2],p:blocks[i]});}}
document.getElementById('blockCount').textContent=occupied.length.toLocaleString();document.getElementById('typeCount').textContent=used.size.toLocaleString();const legend=document.getElementById('legend');for(const i of [...used].sort((a,b)=>PALETTE[a].name.localeCompare(PALETTE[b].name)).slice(0,48)){const row=document.createElement('div');row.className='legend-row';const sw=document.createElement('span');sw.className='swatch';sw.style.background=PALETTE[i].color;const name=document.createElement('span');name.textContent=PALETTE[i].name;row.append(sw,name);legend.append(row);}if(used.size>48){const more=document.createElement('p');more.className='note';more.textContent=(used.size-48)+' more palette entries';legend.append(more);}
const layer=document.getElementById('layer'),toggle=document.getElementById('sliceToggle'),layerLabel=document.getElementById('layerLabel');layer.max=String(Math.max(0,SIZE[1]-1));layer.value=layer.max;function labelLayer(){layerLabel.textContent=toggle.checked?'through Y='+layer.value:'all layers';}layer.addEventListener('input',()=>{labelLayer();rebuildInstances();draw();});toggle.addEventListener('change',()=>{labelLayer();rebuildInstances();draw();});labelLayer();
function hexRgb(hex){return [parseInt(hex.slice(1,3),16),parseInt(hex.slice(3,5),16),parseInt(hex.slice(5,7),16)];}
function makeTile(name,color){const c=document.createElement('canvas');c.width=16;c.height=16;const x=c.getContext('2d'),img=x.createImageData(16,16),base=hexRgb(color),n=name.toLowerCase();let seed=2166136261;for(const ch of n)seed=Math.imul(seed^ch.charCodeAt(0),16777619);const rand=()=>{seed=(Math.imul(seed,1664525)+1013904223)>>>0;return seed>>>24;};for(let y=0;y<16;y++)for(let xx=0;xx<16;xx++){const i=(y*16+xx)*4,noise=(rand()%25)-12;let v=noise;if(n.includes('glass'))v=(xx===1||xx===14||y===1||y===14)?12:-5;else if(n.includes('planks')||n.includes('log')||n.includes('wood'))v+=Math.sin((xx+(rand()%3))*.8)*9+(y%5===0?-13:0);else if(n.includes('bricks')){const row=Math.floor(y/8),offset=row%2?4:0,line=(y%8===0)||((xx+offset)%8===0);v=line?-38:noise+((rand()%9)-4);}else if(n.includes('stone')||n.includes('andesite')||n.includes('deepslate')||n.includes('cobble')){const line=(y%8===0)||((xx+(Math.floor(y/8)%2)*4)%8===0);v=line?-29:noise;}else if(n.includes('leaves')||n.includes('grass')||n.includes('moss'))v+=rand()%18-8;else if(n.includes('metal')||n.includes('iron')||n.includes('copper'))v+=Math.sin(y*.6)*8;img.data[i]=Math.max(0,Math.min(255,base[0]+v));img.data[i+1]=Math.max(0,Math.min(255,base[1]+v));img.data[i+2]=Math.max(0,Math.min(255,base[2]+v));img.data[i+3]=255;}x.putImageData(img,0,0);if(n.includes('planks')){x.strokeStyle='rgba(25,18,12,.25)';x.lineWidth=.7;x.beginPath();x.moveTo(0,5.5);x.lineTo(16,5.5);x.moveTo(0,11);x.lineTo(16,11);x.stroke();}return c;}
function makeAtlas(){const cols=Math.min(16,Math.max(1,Math.ceil(Math.sqrt(PALETTE.length)))),rows=Math.ceil(PALETTE.length/cols),atlas=document.createElement('canvas');atlas.width=cols*16;atlas.height=rows*16;const ctx=atlas.getContext('2d');for(let i=0;i<PALETTE.length;i++)ctx.drawImage(makeTile(PALETTE[i].name,PALETTE[i].color),(i%cols)*16,Math.floor(i/cols)*16);return{atlas,cols,rows};}
let gl=canvas.getContext('webgl2',{alpha:false,antialias:false,powerPreference:'high-performance'}),gpu=null;
function compileShader(type,source){const sh=gl.createShader(type);gl.shaderSource(sh,source);gl.compileShader(sh);if(!gl.getShaderParameter(sh,gl.COMPILE_STATUS))throw new Error(gl.getShaderInfoLog(sh)||'shader compile failed');return sh;}
function setupGpu(){if(!gl)return null;const vs=`#version 300 es\nin vec3 aPosition;in vec2 aUv;in float aShade;in vec3 iOffset;in float iTile;uniform mat4 uViewProjection;uniform vec2 uAtlasGrid;out vec2 vUv;out float vShade;void main(){float col=mod(iTile,uAtlasGrid.x);float row=floor(iTile/uAtlasGrid.x);float texRow=uAtlasGrid.y-1.0-row;vUv=(vec2(col,texRow)+aUv*0.875+0.0625)/uAtlasGrid;vShade=aShade;gl_Position=uViewProjection*vec4(aPosition+iOffset,1.0);}`;
const fs=`#version 300 es\nprecision mediump float;in vec2 vUv;in float vShade;uniform sampler2D uAtlas;out vec4 outColor;void main(){vec4 tex=texture(uAtlas,vUv);outColor=vec4(tex.rgb*vShade,tex.a);}`;
const program=gl.createProgram();gl.attachShader(program,compileShader(gl.VERTEX_SHADER,vs));gl.attachShader(program,compileShader(gl.FRAGMENT_SHADER,fs));gl.linkProgram(program);if(!gl.getProgramParameter(program,gl.LINK_STATUS))throw new Error(gl.getProgramInfoLog(program)||'program link failed');gl.useProgram(program);const vao=gl.createVertexArray();gl.bindVertexArray(vao);
const verts=[];function face(points,shade){const uvs=[[0,0],[1,0],[1,1],[0,1]],ids=[0,1,2,0,2,3];for(const k of ids){const p=points[k];verts.push(p[0],p[1],p[2],uvs[k][0],uvs[k][1],shade);}}
face([[0,1,0],[0,1,1],[1,1,1],[1,1,0]],1.08);face([[1,0,0],[1,1,0],[1,1,1],[1,0,1]],.78);face([[0,0,1],[1,0,1],[1,1,1],[0,1,1]],.88);face([[0,0,0],[1,0,0],[1,0,1],[0,0,1]],.62);face([[1,0,0],[0,0,0],[0,1,0],[1,1,0]],.68);face([[0,0,1],[0,1,1],[0,1,0],[0,0,0]],.74);
const mesh=gl.createBuffer();gl.bindBuffer(gl.ARRAY_BUFFER,mesh);gl.bufferData(gl.ARRAY_BUFFER,new Float32Array(verts),gl.STATIC_DRAW);const stride=6*4;for(const [name,size,offset]of[['aPosition',3,0],['aUv',2,3],['aShade',1,5]]){const loc=gl.getAttribLocation(program,name);gl.enableVertexAttribArray(loc);gl.vertexAttribPointer(loc,size,gl.FLOAT,false,stride,offset*4);}
const atlasData=makeAtlas(),texture=gl.createTexture();gl.bindTexture(gl.TEXTURE_2D,texture);gl.pixelStorei(gl.UNPACK_FLIP_Y_WEBGL,true);gl.texImage2D(gl.TEXTURE_2D,0,gl.RGBA,gl.RGBA,gl.UNSIGNED_BYTE,atlasData.atlas);gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_MIN_FILTER,gl.NEAREST);gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_MAG_FILTER,gl.NEAREST);gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_WRAP_S,gl.CLAMP_TO_EDGE);gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_WRAP_T,gl.CLAMP_TO_EDGE);gl.uniform2f(gl.getUniformLocation(program,'uAtlasGrid'),atlasData.cols,atlasData.rows);gl.uniform1i(gl.getUniformLocation(program,'uAtlas'),0);
const instances=gl.createBuffer(),offsetLoc=gl.getAttribLocation(program,'iOffset'),tileLoc=gl.getAttribLocation(program,'iTile');gl.bindBuffer(gl.ARRAY_BUFFER,instances);gl.enableVertexAttribArray(offsetLoc);gl.vertexAttribPointer(offsetLoc,3,gl.FLOAT,false,16,0);gl.vertexAttribDivisor(offsetLoc,1);gl.enableVertexAttribArray(tileLoc);gl.vertexAttribPointer(tileLoc,1,gl.FLOAT,false,16,12);gl.vertexAttribDivisor(tileLoc,1);gl.enable(gl.DEPTH_TEST);gl.enable(gl.CULL_FACE);gl.cullFace(gl.BACK);gl.clearColor(.055,.071,.09,1);return{program,vao,instances,offsetLoc,tileLoc,texture,viewProjection:gl.getUniformLocation(program,'uViewProjection'),atlasData};}
try{gpu=setupGpu();}catch(e){gpu=null;console.error(e);}
function fallback(){if(canvas.parentElement.querySelector('.error'))return;const note=document.createElement('div');note.className='error';note.textContent='WebGL2 is unavailable in this viewer. Open this offline HTML in a browser with WebGL2 enabled. The embedded download buttons remain available.';canvas.parentElement.append(note);}
function rebuildInstances(){if(!gpu)return;const maxY=toggle.checked?Number(layer.value):SIZE[1]-1,visible=occupied.filter(b=>b.y<=maxY),data=new Float32Array(visible.length*4);for(let i=0;i<visible.length;i++){const b=visible[i];data[i*4]=b.x;data[i*4+1]=b.y;data[i*4+2]=b.z;data[i*4+3]=b.p;}gl.bindBuffer(gl.ARRAY_BUFFER,gpu.instances);gl.bufferData(gl.ARRAY_BUFFER,data,gl.DYNAMIC_DRAW);gpu.count=visible.length;}
function perspective(fovy,aspect,near,far){const f=1/Math.tan(fovy/2),nf=1/(near-far);return new Float32Array([f/aspect,0,0,0,0,f,0,0,0,0,(far+near)*nf,-1,0,0,2*far*near*nf,0]);}
function normalize(v){const n=Math.hypot(...v)||1;return v.map(x=>x/n);}function cross(a,b){return[a[1]*b[2]-a[2]*b[1],a[2]*b[0]-a[0]*b[2],a[0]*b[1]-a[1]*b[0]];}function dot(a,b){return a[0]*b[0]+a[1]*b[1]+a[2]*b[2];}
function lookAt(eye,center,up){const z=normalize([eye[0]-center[0],eye[1]-center[1],eye[2]-center[2]]),x=normalize(cross(up,z)),y=cross(z,x);return new Float32Array([x[0],y[0],z[0],0,x[1],y[1],z[1],0,x[2],y[2],z[2],0,-dot(x,eye),-dot(y,eye),-dot(z,eye),1]);}
function multiply(a,b){const o=new Float32Array(16);for(let c=0;c<4;c++)for(let r=0;r<4;r++)o[c*4+r]=a[r]*b[c*4]+a[4+r]*b[c*4+1]+a[8+r]*b[c*4+2]+a[12+r]*b[c*4+3];return o;}
let yaw=-.72,pitch=.62,distance=Math.max(...SIZE)*1.75,drag=null;function draw(){if(!gpu){fallback();return;}const dpr=Math.min(devicePixelRatio||1,1.5),w=Math.max(1,Math.floor(canvas.clientWidth*dpr)),h=Math.max(1,Math.floor(canvas.clientHeight*dpr));if(canvas.width!==w||canvas.height!==h){canvas.width=w;canvas.height=h;}gl.viewport(0,0,w,h);gl.clear(gl.COLOR_BUFFER_BIT|gl.DEPTH_BUFFER_BIT);const center=[SIZE[0]/2,SIZE[1]/2,SIZE[2]/2],cp=Math.cos(pitch),eye=[center[0]+Math.sin(yaw)*cp*distance,center[1]+Math.sin(pitch)*distance,center[2]+Math.cos(yaw)*cp*distance],vp=multiply(perspective(Math.PI/4,w/h,.1,1000),lookAt(eye,center,[0,1,0]));gl.useProgram(gpu.program);gl.bindVertexArray(gpu.vao);gl.uniformMatrix4fv(gpu.viewProjection,false,vp);gl.activeTexture(gl.TEXTURE0);gl.bindTexture(gl.TEXTURE_2D,gpu.texture);gl.drawArraysInstanced(gl.TRIANGLES,0,36,gpu.count||0);}
const resize=()=>{draw();};new ResizeObserver(resize).observe(canvas);canvas.addEventListener('pointerdown',e=>{drag={x:e.clientX,y:e.clientY};canvas.setPointerCapture(e.pointerId);});canvas.addEventListener('pointermove',e=>{if(!drag)return;yaw+=(e.clientX-drag.x)*.009;pitch=Math.max(-.2,Math.min(1.35,pitch+(e.clientY-drag.y)*.006));drag={x:e.clientX,y:e.clientY};draw();});canvas.addEventListener('pointerup',()=>drag=null);canvas.addEventListener('pointercancel',()=>drag=null);canvas.addEventListener('wheel',e=>{e.preventDefault();distance=Math.max(2,Math.min(500,distance*(e.deltaY<0?.9:1.1)));draw();},{passive:false});document.getElementById('reset').addEventListener('click',()=>{yaw=-.72;pitch=.62;distance=Math.max(...SIZE)*1.75;draw();});rebuildInstances();draw();
function download(key,name,mime){const bin=atob(MODEL.downloads[key]),chunk=1<<16,parts=[];for(let i=0;i<bin.length;i+=chunk){const part=bin.slice(i,i+chunk),bytes=new Uint8Array(part.length);for(let j=0;j<part.length;j++)bytes[j]=part.charCodeAt(j);parts.push(bytes);}const blob=new Blob(parts,{type:mime}),url=URL.createObjectURL(blob),a=document.createElement('a');a.href=url;a.download=name;a.click();setTimeout(()=>URL.revokeObjectURL(url),2000);}
const stem=(MODEL.name||'bedrock-structure').toLowerCase().replace(/[^a-z0-9_-]+/g,'-').replace(/^-+|-+$/g,'')||'bedrock-structure';document.querySelectorAll('[data-file]').forEach(btn=>btn.addEventListener('click',()=>{const kind=btn.dataset.file;download(kind,stem+'.'+kind,kind==='mcstructure'?'application/octet-stream':'application/zip');}));
</script></body></html>
"##;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn standalone_page_embeds_texture_preview_and_downloads() {
        let s = Structure::new("x".into(), "Tiny <keep>".into(), [1, 1, 1]).unwrap();
        let html = render_html(&s, b"nbt", b"pack", b"addon").unwrap();
        assert!(html.contains("Download .mcaddon"));
        assert!(html.contains("webgl2"));
        assert!(html.contains("drawArraysInstanced"));
        assert!(html.contains("procedural pixel textures"));
        assert!(html.contains("\\u003ckeep\\u003e"));
        assert!(!html.contains("fetch("));
    }
    #[test]
    fn base64_encodes_padding() {
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
    }
}
