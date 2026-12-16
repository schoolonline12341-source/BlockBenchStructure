use crate::{
    json::Json,
    nbt::{self, Tag},
};
use std::collections::BTreeMap;

const MAX_DIMENSION: usize = 512;
const MAX_VOLUME: usize = 2_000_000;
const DEFAULT_BLOCK_VERSION: i32 = 18_168_865;

#[derive(Clone, Debug, PartialEq)]
pub struct PaletteEntry {
    pub name: String,
    pub states: BTreeMap<String, Tag>,
    pub version: i32,
    pub extra: BTreeMap<String, Tag>,
}
#[derive(Clone, Debug)]
pub struct Structure {
    pub id: String,
    pub name: String,
    pub size: [usize; 3],
    pub blocks: Vec<u32>,
    pub liquids: Vec<i32>,
    pub palette: Vec<PaletteEntry>,
    pub entities: Tag,
    pub block_position_data: Tag,
    pub format_version: i32,
    pub root_name: String,
    root_extra: BTreeMap<String, Tag>,
    structure_extra: BTreeMap<String, Tag>,
    palette_extra: BTreeMap<String, Tag>,
}

impl Structure {
    pub fn new(id: String, name: String, size: [usize; 3]) -> Result<Self, String> {
        let volume = checked_volume(size)?;
        let air = PaletteEntry {
            name: "minecraft:air".into(),
            states: BTreeMap::new(),
            version: DEFAULT_BLOCK_VERSION,
            extra: BTreeMap::new(),
        };
        Ok(Self {
            id,
            name,
            size,
            blocks: vec![0; volume],
            liquids: vec![-1; volume],
            palette: vec![air],
            entities: Tag::List(10, Vec::new()),
            block_position_data: Tag::Compound(BTreeMap::new()),
            format_version: 1,
            root_name: "".into(),
            root_extra: BTreeMap::new(),
            structure_extra: BTreeMap::new(),
            palette_extra: BTreeMap::new(),
        })
    }
    pub fn from_mcstructure(id: String, name: String, bytes: &[u8]) -> Result<Self, String> {
        let (root_name, root) = nbt::parse(bytes)?;
        let root_map = root
            .compound()
            .ok_or("mcstructure root is not a compound")?;
        let size_tag = root_map
            .get("size")
            .ok_or("mcstructure is missing root 'size'")?;
        let size_list = size_tag.list().ok_or("root 'size' must be an NBT list")?.1;
        if size_list.len() != 3 {
            return Err("root 'size' must contain exactly three dimensions [x, y, z]".into());
        }
        let mut size = [0usize; 3];
        for i in 0..3 {
            size[i] = size_list[i]
                .int()
                .ok_or("size entries must be NBT Int tags")? as usize;
        }
        let volume = checked_volume(size)?;
        let structure_tag = root_map
            .get("structure")
            .ok_or("mcstructure is missing 'structure'")?;
        let structure_map = structure_tag
            .compound()
            .ok_or("'structure' must be an NBT compound")?;
        let indices_tag = structure_map
            .get("block_indices")
            .ok_or("structure is missing 'block_indices'")?;
        let layers = indices_tag
            .list()
            .ok_or("'block_indices' must be an NBT list")?
            .1;
        if layers.is_empty() {
            return Err("'block_indices' must include the solid block layer".into());
        }
        let layer0 = match &layers[0] {
            Tag::IntArray(v) => v,
            _ => return Err("solid block_indices layer must be an IntArray".into()),
        };
        if layer0.len() != volume {
            return Err(format!(
                "solid block layer has {} cells but size requires {volume}",
                layer0.len()
            ));
        }
        let mut layers_vec = Vec::new();
        for layer in layers {
            if let Tag::IntArray(v) = layer {
                layers_vec.push(v.clone());
            } else {
                return Err("block_indices contains a non-IntArray layer".into());
            }
        }
        let mut liquids = layers_vec
            .get(1)
            .cloned()
            .unwrap_or_else(|| vec![-1; volume]);
        if liquids.len() != volume {
            return Err("liquid block layer length does not match structure size".into());
        }
        let palette_tag = structure_map
            .get("palette")
            .ok_or("structure is missing palette")?;
        let palette_map = palette_tag
            .compound()
            .ok_or("'palette' must be an NBT compound")?;
        let default_tag = palette_map
            .get("default")
            .ok_or("palette is missing 'default'")?;
        let default_map = default_tag
            .compound()
            .ok_or("palette.default must be an NBT compound")?;
        let block_palette_tag = default_map
            .get("block_palette")
            .ok_or("palette.default is missing 'block_palette'")?;
        let entries = block_palette_tag
            .list()
            .ok_or("block_palette must be an NBT list")?
            .1;
        let mut palette = Vec::new();
        for entry in entries {
            let map = entry
                .compound()
                .ok_or("block palette entries must be compounds")?;
            let name = map
                .get("name")
                .and_then(Tag::string)
                .ok_or("block palette entry is missing string 'name'")?
                .to_string();
            let states = map
                .get("states")
                .and_then(Tag::compound)
                .cloned()
                .ok_or("block palette entry is missing compound 'states'")?;
            let version = map
                .get("version")
                .and_then(Tag::int)
                .unwrap_or(DEFAULT_BLOCK_VERSION);
            let extra = map
                .iter()
                .filter(|(k, _)| *k != "name" && *k != "states" && *k != "version")
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            palette.push(PaletteEntry {
                name,
                states,
                version,
                extra,
            });
        }
        if palette.is_empty() {
            return Err("block palette cannot be empty".into());
        }
        let mut blocks = Vec::with_capacity(volume);
        for (idx, value) in layer0.iter().enumerate() {
            if *value < 0 {
                blocks.push(air_index(&palette) as u32);
            } else if (*value as usize) >= palette.len() {
                return Err(format!(
                    "block index {} at cell {idx} exceeds palette length {}",
                    value,
                    palette.len()
                ));
            } else {
                blocks.push(*value as u32);
            }
        }
        for value in &mut liquids {
            if *value < -1 || (*value >= 0 && *value as usize >= palette.len()) {
                return Err(format!("invalid liquid palette index {value}"));
            }
        }
        if air_index_opt(&palette).is_none() {
            palette.insert(
                0,
                PaletteEntry {
                    name: "minecraft:air".into(),
                    states: BTreeMap::new(),
                    version: DEFAULT_BLOCK_VERSION,
                    extra: BTreeMap::new(),
                },
            );
            for v in &mut blocks {
                *v += 1;
            }
            for v in &mut liquids {
                if *v >= 0 {
                    *v += 1;
                }
            }
        }
        let entities = structure_map
            .get("entities")
            .cloned()
            .unwrap_or(Tag::List(10, Vec::new()));
        let block_position_data = structure_map
            .get("block_position_data")
            .cloned()
            .unwrap_or(Tag::Compound(BTreeMap::new()));
        let format_version = root_map
            .get("format_version")
            .and_then(Tag::int)
            .unwrap_or(1);
        let root_extra = root_map
            .iter()
            .filter(|(k, _)| !["size", "structure", "format_version"].contains(&k.as_str()))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let structure_extra = structure_map
            .iter()
            .filter(|(k, _)| {
                ![
                    "block_indices",
                    "palette",
                    "entities",
                    "block_position_data",
                ]
                .contains(&k.as_str())
            })
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let palette_extra = default_map
            .iter()
            .filter(|(k, _)| k.as_str() != "block_palette")
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        Ok(Self {
            id,
            name,
            size,
            blocks,
            liquids: std::mem::take(&mut liquids),
            palette,
            entities,
            block_position_data,
            format_version,
            root_name,
            root_extra,
            structure_extra,
            palette_extra,
        })
    }
    pub fn to_mcstructure(&self) -> Result<Vec<u8>, String> {
        checked_volume(self.size)?;
        let mut root = self.root_extra.clone();
        root.insert("format_version".into(), Tag::Int(self.format_version));
        root.insert(
            "size".into(),
            Tag::List(3, self.size.iter().map(|v| Tag::Int(*v as i32)).collect()),
        );
        let entries: Vec<Tag> = self
            .palette
            .iter()
            .map(|entry| {
                let mut map = entry.extra.clone();
                map.insert("name".into(), Tag::String(entry.name.clone()));
                map.insert("states".into(), Tag::Compound(entry.states.clone()));
                map.insert("version".into(), Tag::Int(entry.version));
                Tag::Compound(map)
            })
            .collect();
        let mut default = self.palette_extra.clone();
        default.insert("block_palette".into(), Tag::List(10, entries));
        let mut palette = BTreeMap::new();
        palette.insert("default".into(), Tag::Compound(default));
        let mut structure = self.structure_extra.clone();
        structure.insert(
            "block_indices".into(),
            Tag::List(
                11,
                vec![
                    Tag::IntArray(self.blocks.iter().map(|v| *v as i32).collect()),
                    Tag::IntArray(self.liquids.clone()),
                ],
            ),
        );
        structure.insert("palette".into(), Tag::Compound(palette));
        structure.insert("entities".into(), self.entities.clone());
        structure.insert(
            "block_position_data".into(),
            self.block_position_data.clone(),
        );
        root.insert("structure".into(), Tag::Compound(structure));
        nbt::write(&self.root_name, &Tag::Compound(root))
    }
    pub fn index(&self, x: usize, y: usize, z: usize) -> usize {
        x + self.size[0] * (z + self.size[2] * y)
    }
    pub fn set_block(&mut self, pos: [usize; 3], entry: PaletteEntry) -> Result<(), String> {
        self.check_pos(pos)?;
        let palette_idx = self.intern(entry)?;
        let idx = self.index(pos[0], pos[1], pos[2]);
        let old_name = self.block_name(idx).to_string();
        let new_name = self.palette[palette_idx].name.clone();
        self.blocks[idx] = palette_idx as u32;
        if old_name != new_name {
            self.remove_position_data(idx);
        }
        Ok(())
    }
    pub fn intern(&mut self, entry: PaletteEntry) -> Result<usize, String> {
        if entry.name.is_empty() || entry.name.len() > 256 {
            return Err("block name must be 1 to 256 characters".into());
        }
        if let Some(idx) = self
            .palette
            .iter()
            .position(|p| p.name == entry.name && p.states == entry.states)
        {
            return Ok(idx);
        }
        if self.palette.len() >= 65536 {
            return Err("structure palette exceeds 65536 entries".into());
        }
        self.palette.push(entry);
        Ok(self.palette.len() - 1)
    }
    pub fn block_name(&self, idx: usize) -> &str {
        self.palette
            .get(self.blocks[idx] as usize)
            .map(|v| v.name.as_str())
            .unwrap_or("minecraft:air")
    }
    pub fn check_pos(&self, pos: [usize; 3]) -> Result<(), String> {
        for i in 0..3 {
            if pos[i] >= self.size[i] {
                return Err(format!(
                    "coordinate {:?} is outside size {:?}",
                    pos, self.size
                ));
            }
        }
        Ok(())
    }
    fn remove_position_data(&mut self, index: usize) {
        if let Tag::Compound(entries) = &mut self.block_position_data {
            entries.remove(&index.to_string());
        }
    }
    fn entities_empty(&self) -> bool {
        matches!(&self.entities,Tag::List(_,items) if items.is_empty())
    }
    fn transformed_position_data(
        &self,
        rotation: i32,
        mirror: Option<&str>,
        new_size: [usize; 3],
    ) -> Result<Tag, String> {
        let entries =
            match &self.block_position_data {
                Tag::Compound(v) => v,
                _ => return Err(
                    "cannot transform: block_position_data is not a compound; no data was changed"
                        .into(),
                ),
            };
        let mut next = BTreeMap::new();
        let [sx, _, sz] = self.size;
        for (key, value) in entries {
            let index:usize=key.parse().map_err(|_|format!("cannot transform: block_position_data key '{key}' is not a numeric block index"))?;
            if index >= self.blocks.len() {
                return Err(format!(
                    "cannot transform: block_position_data index {index} is outside the structure"
                ));
            }
            let x = index % sx;
            let z = (index / sx) % sz;
            let y = index / (sx * sz);
            let mut ax = x;
            let mut az = z;
            if mirror == Some("x") {
                ax = sx - 1 - ax;
            }
            if mirror == Some("z") {
                az = sz - 1 - az;
            }
            let (nx, nz) = match rotation {
                0 => (ax, az),
                90 => (sz - 1 - az, ax),
                180 => (sx - 1 - ax, sz - 1 - az),
                270 => (az, sx - 1 - ax),
                _ => return Err("invalid rotation".into()),
            };
            let new_index = nx + new_size[0] * (nz + new_size[2] * y);
            if next.insert(new_index.to_string(), value.clone()).is_some() {
                return Err("transform maps multiple block-position records to one cell".into());
            }
        }
        Ok(Tag::Compound(next))
    }
    fn resized_position_data(&self, new_size: [usize; 3]) -> Result<(Tag, bool), String> {
        let entries = match &self.block_position_data {
            Tag::Compound(v) => v,
            _ => {
                return Err(
                    "cannot resize: block_position_data is not a compound; no data was changed"
                        .into(),
                )
            }
        };
        let mut next = BTreeMap::new();
        let [sx, _, sz] = self.size;
        let mut discarded = false;
        for (key, value) in entries {
            let index: usize = key.parse().map_err(|_| {
                format!(
                    "cannot resize: block_position_data key '{key}' is not a numeric block index"
                )
            })?;
            if index >= self.blocks.len() {
                return Err(format!(
                    "cannot resize: block_position_data index {index} is outside the structure"
                ));
            }
            let x = index % sx;
            let z = (index / sx) % sz;
            let y = index / (sx * sz);
            if x < new_size[0] && y < new_size[1] && z < new_size[2] {
                let mapped = x + new_size[0] * (z + new_size[2] * y);
                next.insert(mapped.to_string(), value.clone());
            } else {
                discarded = true;
            }
        }
        Ok((Tag::Compound(next), discarded))
    }
    pub fn info(&self) -> Json {
        let mut counts = BTreeMap::<String, usize>::new();
        for index in &self.blocks {
            *counts
                .entry(
                    self.palette
                        .get(*index as usize)
                        .map(|p| p.name.clone())
                        .unwrap_or_else(|| "minecraft:air".into()),
                )
                .or_default() += 1;
        }
        let palette: Vec<Json> = self
            .palette
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let mut o = Json::object();
                o.insert("index", Json::Number(i as f64));
                o.insert("name", Json::String(p.name.clone()));
                o.insert("states", Tag::Compound(p.states.clone()).as_json());
                o
            })
            .collect();
        let counts_json = Json::Object(
            counts
                .iter()
                .map(|(k, v)| (k.clone(), Json::Number(*v as f64)))
                .collect(),
        );
        let mut out = Json::object();
        out.insert("id", Json::String(self.id.clone()));
        out.insert("name", Json::String(self.name.clone()));
        out.insert("size", nums(self.size));
        out.insert("volume", Json::Number(self.blocks.len() as f64));
        out.insert("palette", Json::Array(palette));
        out.insert("block_counts", counts_json);
        out.insert(
            "entity_count",
            Json::Number(self.entities.list().map(|(_, v)| v.len()).unwrap_or(0) as f64),
        );
        out.insert(
            "block_position_data_count",
            Json::Number(
                self.block_position_data
                    .compound()
                    .map(|v| v.len())
                    .unwrap_or(0) as f64,
            ),
        );
        out.insert("format_version", Json::Number(self.format_version as f64));
        out
    }
    pub fn block_at(&self, pos: [usize; 3]) -> Result<Json, String> {
        self.check_pos(pos)?;
        let idx = self.index(pos[0], pos[1], pos[2]);
        let p = &self.palette[self.blocks[idx] as usize];
        let mut o = Json::object();
        o.insert("position", nums(pos));
        o.insert("name", Json::String(p.name.clone()));
        o.insert("states", Tag::Compound(p.states.clone()).as_json());
        Ok(o)
    }
    pub fn fill(
        &mut self,
        from: [usize; 3],
        to: [usize; 3],
        entry: PaletteEntry,
    ) -> Result<usize, String> {
        self.check_pos(from)?;
        self.check_pos(to)?;
        for i in 0..3 {
            if from[i] > to[i] {
                return Err("fill 'from' coordinates must be <= 'to' on every axis".into());
            }
        }
        let pi = self.intern(entry)?;
        let mut count = 0;
        for y in from[1]..=to[1] {
            for z in from[2]..=to[2] {
                for x in from[0]..=to[0] {
                    let idx = self.index(x, y, z);
                    let old = self.block_name(idx).to_string();
                    let new = self.palette[pi].name.clone();
                    self.blocks[idx] = pi as u32;
                    if old != new {
                        self.remove_position_data(idx);
                    }
                    count += 1;
                }
            }
        }
        Ok(count)
    }
    pub fn replace(&mut self, from: &str, entry: PaletteEntry) -> Result<usize, String> {
        let pi = self.intern(entry)?;
        let to = self.palette[pi].name.clone();
        let mut count = 0;
        for idx in 0..self.blocks.len() {
            if self.block_name(idx) == from {
                self.blocks[idx] = pi as u32;
                if from != to {
                    self.remove_position_data(idx);
                }
                count += 1;
            }
        }
        Ok(count)
    }
    pub fn transform(&mut self, rotation: i32, mirror: Option<&str>) -> Result<(), String> {
        if ![0, 90, 180, 270].contains(&rotation) {
            return Err("rotation must be 0, 90, 180, or 270 degrees".into());
        }
        if let Some(m) = mirror {
            if m != "x" && m != "z" {
                return Err("mirror must be 'x', 'z', or omitted".into());
            }
        }
        if !self.entities_empty() {
            return Err("rotation and mirroring of structures with entities is not supported yet; structure was left unchanged".into());
        }
        let [sx, sy, sz] = self.size;
        let new_size = if rotation == 90 || rotation == 270 {
            [sz, sy, sx]
        } else {
            self.size
        };
        let volume = checked_volume(new_size)?;
        let position_data = self.transformed_position_data(rotation, mirror, new_size)?;
        let mut next = vec![0u32; volume];
        let mut next_liquid = vec![-1i32; volume];
        for y in 0..sy {
            for z in 0..sz {
                for x in 0..sx {
                    let mut ax = x;
                    let mut az = z;
                    if mirror == Some("x") {
                        ax = sx - 1 - ax;
                    }
                    if mirror == Some("z") {
                        az = sz - 1 - az;
                    }
                    let (nx, nz) = match rotation {
                        0 => (ax, az),
                        90 => (sz - 1 - az, ax),
                        180 => (sx - 1 - ax, sz - 1 - az),
                        270 => (az, sx - 1 - ax),
                        _ => unreachable!(),
                    };
                    let old = self.index(x, y, z);
                    let new = nx + new_size[0] * (nz + new_size[2] * y);
                    next[new] = self.blocks[old];
                    next_liquid[new] = self.liquids[old];
                }
            }
        }
        self.size = new_size;
        self.blocks = next;
        self.liquids = next_liquid;
        self.block_position_data = position_data;
        Ok(())
    }
    pub fn resize(&mut self, new_size: [usize; 3], allow_truncate: bool) -> Result<(), String> {
        let new_vol = checked_volume(new_size)?;
        if new_size == self.size {
            return Ok(());
        }
        if !self.entities_empty() {
            return Err("resizing structures with entities is not supported yet; structure was left unchanged".into());
        }
        let (position_data, position_data_discarded) = self.resized_position_data(new_size)?;
        let mut next = vec![0u32; new_vol];
        let mut next_liquid = vec![-1i32; new_vol];
        let mut discarded = position_data_discarded;
        for y in 0..self.size[1] {
            for z in 0..self.size[2] {
                for x in 0..self.size[0] {
                    let old = self.index(x, y, z);
                    if x < new_size[0] && y < new_size[1] && z < new_size[2] {
                        let n = x + new_size[0] * (z + new_size[2] * y);
                        next[n] = self.blocks[old];
                        next_liquid[n] = self.liquids[old];
                    } else if self.block_name(old) != "minecraft:air" || self.liquids[old] >= 0 {
                        discarded = true;
                    }
                }
            }
        }
        if discarded && !allow_truncate {
            return Err("resize would discard non-air blocks or liquids; retry with confirm_truncate=true after reviewing the affected volume".into());
        }
        self.size = new_size;
        self.blocks = next;
        self.liquids = next_liquid;
        self.block_position_data = position_data;
        Ok(())
    }
    pub fn slice(&self, y: usize, limit: usize) -> Result<Json, String> {
        if y >= self.size[1] {
            return Err(format!("y layer {y} is outside height {}", self.size[1]));
        }
        let mut cells = Vec::new();
        for z in 0..self.size[2] {
            for x in 0..self.size[0] {
                if cells.len() >= limit {
                    break;
                }
                let idx = self.index(x, y, z);
                let p = &self.palette[self.blocks[idx] as usize];
                let mut o = Json::object();
                o.insert("x", Json::Number(x as f64));
                o.insert("z", Json::Number(z as f64));
                o.insert("name", Json::String(p.name.clone()));
                if !p.states.is_empty() {
                    o.insert("states", Tag::Compound(p.states.clone()).as_json());
                }
                cells.push(o);
            }
        }
        let returned = cells.len();
        let mut out = Json::object();
        out.insert("id", Json::String(self.id.clone()));
        out.insert("y", Json::Number(y as f64));
        out.insert("size", nums(self.size));
        out.insert("cells", Json::Array(cells));
        out.insert("returned", Json::Number(returned as f64));
        out.insert("truncated", Json::Bool(self.size[0] * self.size[2] > limit));
        Ok(out)
    }
}
fn checked_volume(size: [usize; 3]) -> Result<usize, String> {
    if size.iter().any(|d| *d == 0 || *d > MAX_DIMENSION) {
        return Err(format!(
            "each dimension must be between 1 and {MAX_DIMENSION}"
        ));
    }
    let v = size[0]
        .checked_mul(size[1])
        .and_then(|n| n.checked_mul(size[2]))
        .ok_or("structure volume overflow")?;
    if v > MAX_VOLUME {
        return Err(format!(
            "volume {v} exceeds the {MAX_VOLUME} cell safety limit"
        ));
    }
    Ok(v)
}
fn air_index(palette: &[PaletteEntry]) -> usize {
    air_index_opt(palette).unwrap_or(0)
}
fn air_index_opt(palette: &[PaletteEntry]) -> Option<usize> {
    palette.iter().position(|e| {
        e.name == "minecraft:air"
            || e.name == "minecraft:cave_air"
            || e.name == "minecraft:void_air"
    })
}
fn nums<const N: usize>(v: [usize; N]) -> Json {
    Json::Array(v.into_iter().map(|n| Json::Number(n as f64)).collect())
}

pub fn parse_block(value: &Json) -> Result<PaletteEntry, String> {
    let (name, states) = if let Some(s) = value.as_str() {
        (s, None)
    } else {
        (
            value
                .get("name")
                .and_then(Json::as_str)
                .ok_or("block must be a block identifier string or an object with 'name'")?,
            value.get("states"),
        )
    };
    if !name.contains(':')
        || name
            .chars()
            .any(|c| !(c.is_ascii_alphanumeric() || c == '_' || c == ':' || c == '-' || c == '.'))
    {
        return Err(format!("invalid namespaced block identifier '{name}'"));
    }
    let mut converted = BTreeMap::new();
    if let Some(Json::Object(s)) = states {
        for (k, v) in s {
            converted.insert(k.clone(), nbt::from_json(v)?);
        }
    } else if states.is_some() {
        return Err("block 'states' must be an object".into());
    }
    Ok(PaletteEntry {
        name: name.into(),
        states: converted,
        version: DEFAULT_BLOCK_VERSION,
        extra: BTreeMap::new(),
    })
}
pub fn json_coord(value: &Json, field: &str) -> Result<[usize; 3], String> {
    let a = value
        .as_array()
        .ok_or_else(|| format!("'{field}' must be [x,y,z]"))?;
    if a.len() != 3 {
        return Err(format!("'{field}' must contain exactly three values"));
    }
    let mut out = [0; 3];
    for i in 0..3 {
        let n = a[i]
            .as_i64()
            .ok_or_else(|| format!("'{field}' entries must be integers"))?;
        if n < 0 || n > MAX_DIMENSION as i64 {
            return Err(format!(
                "'{field}' coordinates must be non-negative and at most {MAX_DIMENSION}"
            ));
        }
        out[i] = n as usize;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn new_roundtrips_through_nbt() {
        let s = Structure::new("x".into(), "x".into(), [2, 3, 4]).unwrap();
        let bytes = s.to_mcstructure().unwrap();
        let (name, root) = nbt::parse(&bytes).unwrap();
        assert_eq!(name, "");
        assert!(root.compound().unwrap().contains_key("structure"));
        let s2 = Structure::from_mcstructure("x".into(), "x".into(), &bytes).unwrap();
        assert_eq!(s2.size, [2, 3, 4]);
        assert_eq!(s2.blocks.len(), 24);
    }
    #[test]
    fn transform_preserves_cell_count() {
        let mut s = Structure::new("x".into(), "x".into(), [2, 1, 3]).unwrap();
        s.set_block(
            [0, 0, 2],
            parse_block(&Json::String("minecraft:stone".into())).unwrap(),
        )
        .unwrap();
        s.transform(90, None).unwrap();
        assert_eq!(s.size, [3, 1, 2]);
        let i = s.index(0, 0, 0);
        assert_ne!(s.block_name(i), "minecraft:air");
    }
    #[test]
    fn transform_remaps_block_position_nbt() {
        let mut s = Structure::new("x".into(), "x".into(), [3, 1, 2]).unwrap();
        let mut data = BTreeMap::new();
        data.insert("3".into(), Tag::Compound(BTreeMap::new()));
        s.block_position_data = Tag::Compound(data);
        s.transform(90, None).unwrap();
        let entries = s.block_position_data.compound().unwrap();
        assert!(entries.contains_key("0"));
    }
    #[test]
    fn transforms_refuse_entities_without_mutating() {
        let mut s = Structure::new("x".into(), "x".into(), [2, 1, 2]).unwrap();
        s.entities = Tag::List(10, vec![Tag::Compound(BTreeMap::new())]);
        assert!(s.transform(90, None).is_err());
        assert_eq!(s.size, [2, 1, 2]);
    }
}
