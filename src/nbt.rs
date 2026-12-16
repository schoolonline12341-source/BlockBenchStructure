use std::collections::BTreeMap;
use std::io::Write;
use std::process::{Command, Stdio};

#[derive(Clone, Debug, PartialEq)]
pub enum Tag {
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    ByteArray(Vec<i8>),
    String(String),
    List(u8, Vec<Tag>),
    Compound(BTreeMap<String, Tag>),
    IntArray(Vec<i32>),
    LongArray(Vec<i64>),
}
impl Tag {
    pub fn id(&self) -> u8 {
        match self {
            Tag::Byte(_) => 1,
            Tag::Short(_) => 2,
            Tag::Int(_) => 3,
            Tag::Long(_) => 4,
            Tag::Float(_) => 5,
            Tag::Double(_) => 6,
            Tag::ByteArray(_) => 7,
            Tag::String(_) => 8,
            Tag::List(_, _) => 9,
            Tag::Compound(_) => 10,
            Tag::IntArray(_) => 11,
            Tag::LongArray(_) => 12,
        }
    }
    pub fn compound(&self) -> Option<&BTreeMap<String, Tag>> {
        if let Tag::Compound(v) = self {
            Some(v)
        } else {
            None
        }
    }
    pub fn int(&self) -> Option<i32> {
        if let Tag::Int(v) = self {
            Some(*v)
        } else {
            None
        }
    }
    pub fn string(&self) -> Option<&str> {
        if let Tag::String(v) = self {
            Some(v)
        } else {
            None
        }
    }
    pub fn list(&self) -> Option<(u8, &[Tag])> {
        if let Tag::List(id, v) = self {
            Some((*id, v))
        } else {
            None
        }
    }
    pub fn as_json(&self) -> crate::json::Json {
        use crate::json::Json;
        match self {
            Tag::Byte(v) => Json::Number(*v as f64),
            Tag::Short(v) => Json::Number(*v as f64),
            Tag::Int(v) => Json::Number(*v as f64),
            Tag::Long(v) => Json::Number(*v as f64),
            Tag::Float(v) => Json::Number(*v as f64),
            Tag::Double(v) => Json::Number(*v),
            Tag::String(v) => Json::String(v.clone()),
            Tag::ByteArray(v) => Json::Array(v.iter().map(|x| Json::Number(*x as f64)).collect()),
            Tag::IntArray(v) => Json::Array(v.iter().map(|x| Json::Number(*x as f64)).collect()),
            Tag::LongArray(v) => Json::Array(v.iter().map(|x| Json::Number(*x as f64)).collect()),
            Tag::List(_, v) => Json::Array(v.iter().map(Tag::as_json).collect()),
            Tag::Compound(v) => {
                Json::Object(v.iter().map(|(k, v)| (k.clone(), v.as_json())).collect())
            }
        }
    }
}

pub fn from_json(value: &crate::json::Json) -> Result<Tag, String> {
    use crate::json::Json;
    match value {
        Json::Bool(v) => Ok(Tag::Byte(if *v { 1 } else { 0 })),
        Json::Number(v) if v.fract() == 0.0 && *v >= i32::MIN as f64 && *v <= i32::MAX as f64 => {
            Ok(Tag::Int(*v as i32))
        }
        Json::Number(v) if v.fract() == 0.0 && *v >= i64::MIN as f64 && *v <= i64::MAX as f64 => {
            Ok(Tag::Long(*v as i64))
        }
        Json::Number(v) => Ok(Tag::Double(*v)),
        Json::String(v) => Ok(Tag::String(v.clone())),
        Json::Null => Err("NBT block states do not support null values".into()),
        Json::Array(items) => {
            if items.is_empty() {
                return Ok(Tag::List(0, Vec::new()));
            }
            let converted: Result<Vec<Tag>, String> = items.iter().map(from_json).collect();
            let converted = converted?;
            let id = converted[0].id();
            if converted.iter().any(|tag| tag.id() != id) {
                return Err("NBT lists must contain one value type".into());
            }
            Ok(Tag::List(id, converted))
        }
        Json::Object(items) => {
            let mut out = BTreeMap::new();
            for (k, v) in items {
                out.insert(k.clone(), from_json(v)?);
            }
            Ok(Tag::Compound(out))
        }
    }
}

pub fn parse(bytes: &[u8]) -> Result<(String, Tag), String> {
    let data = if bytes.starts_with(&[0x1f, 0x8b]) {
        gunzip(bytes)?
    } else {
        bytes.to_vec()
    };
    if data.len() > 128 * 1024 * 1024 {
        return Err("NBT file exceeds 128 MiB safety limit".into());
    }
    let mut reader = Reader {
        bytes: &data,
        at: 0,
        depth: 0,
        tags: 0,
    };
    let id = reader.byte()? as u8;
    if id != 10 {
        return Err(format!("root NBT tag is {id}, expected Compound (10)"));
    }
    let name = reader.string()?;
    let root = reader.payload(10)?;
    if reader.at != data.len() {
        return Err(format!(
            "{} trailing bytes after root compound",
            data.len() - reader.at
        ));
    }
    Ok((name, root))
}
pub fn write(root_name: &str, root: &Tag) -> Result<Vec<u8>, String> {
    if root.id() != 10 {
        return Err("root tag must be a Compound".into());
    }
    let mut out = Vec::new();
    out.push(10);
    put_string(&mut out, root_name)?;
    write_payload(&mut out, root, 0)?;
    Ok(out)
}
pub fn gunzip(bytes: &[u8]) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let mut child = Command::new("gzip")
        .arg("-dc")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("gzip is required to read compressed NBT: {e}"))?;
    let mut input = child.stdin.take().ok_or("could not open gzip stdin")?;
    let compressed = bytes.to_vec();
    let writer = std::thread::spawn(move || input.write_all(&compressed));
    let mut stdout = child.stdout.take().ok_or("could not open gzip stdout")?;
    let mut output = Vec::new();
    stdout
        .by_ref()
        .take(128 * 1024 * 1024 + 1)
        .read_to_end(&mut output)
        .map_err(|e| format!("read decompressed NBT: {e}"))?;
    if output.len() > 128 * 1024 * 1024 {
        let _ = child.kill();
        let _ = child.wait();
        let _ = writer.join();
        return Err("decompressed NBT exceeds 128 MiB safety limit".into());
    }
    let write_result = writer.join().map_err(|_| "gzip input worker failed")?;
    write_result.map_err(|e| format!("gzip input failed: {e}"))?;
    let status = child.wait().map_err(|e| format!("gzip failed: {e}"))?;
    if !status.success() {
        return Err("invalid gzip NBT".into());
    }
    Ok(output)
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
    depth: usize,
    tags: usize,
}
impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let end = self.at.checked_add(n).ok_or("NBT offset overflow")?;
        if end > self.bytes.len() {
            return Err(format!("truncated NBT at byte {}", self.at));
        }
        let s = &self.bytes[self.at..end];
        self.at = end;
        Ok(s)
    }
    fn byte(&mut self) -> Result<i8, String> {
        Ok(self.take(1)?[0] as i8)
    }
    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }
    fn short(&mut self) -> Result<i16, String> {
        Ok(i16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn int(&mut self) -> Result<i32, String> {
        Ok(i32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn long(&mut self) -> Result<i64, String> {
        Ok(i64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn string(&mut self) -> Result<String, String> {
        let n = self.short()? as u16 as usize;
        String::from_utf8(self.take(n)?.to_vec())
            .map_err(|_| "NBT string is not valid UTF-8".into())
    }
    fn length(&mut self) -> Result<usize, String> {
        let n = self.int()?;
        if n < 0 || n as usize > 32_000_000 {
            return Err(format!("invalid NBT collection length {n}"));
        }
        Ok(n as usize)
    }
    fn payload(&mut self, id: u8) -> Result<Tag, String> {
        self.tags += 1;
        if self.tags > 4_000_000 {
            return Err("NBT tag count exceeds safety limit".into());
        }
        match id {
            1 => Ok(Tag::Byte(self.byte()?)),
            2 => Ok(Tag::Short(self.short()?)),
            3 => Ok(Tag::Int(self.int()?)),
            4 => Ok(Tag::Long(self.long()?)),
            5 => Ok(Tag::Float(f32::from_bits(u32::from_le_bytes(
                self.take(4)?.try_into().unwrap(),
            )))),
            6 => Ok(Tag::Double(f64::from_bits(u64::from_le_bytes(
                self.take(8)?.try_into().unwrap(),
            )))),
            7 => {
                let n = self.length()?;
                Ok(Tag::ByteArray(
                    self.take(n)?.iter().map(|v| *v as i8).collect(),
                ))
            }
            8 => Ok(Tag::String(self.string()?)),
            9 => {
                let element_id = self.u8()?;
                let n = self.length()?;
                if element_id > 12 || (element_id == 0 && n > 0) {
                    return Err(format!("invalid NBT list element type {element_id}"));
                }
                self.depth += 1;
                if self.depth > 128 {
                    return Err("NBT nesting exceeds 128 levels".into());
                }
                let mut list = Vec::with_capacity(n.min(1_000_000));
                for _ in 0..n {
                    list.push(self.payload(element_id)?);
                }
                self.depth -= 1;
                Ok(Tag::List(element_id, list))
            }
            10 => {
                self.depth += 1;
                if self.depth > 128 {
                    return Err("NBT nesting exceeds 128 levels".into());
                }
                let mut map = BTreeMap::new();
                loop {
                    let child = self.u8()?;
                    if child == 0 {
                        break;
                    }
                    if child > 12 {
                        return Err(format!("unknown NBT tag type {child}"));
                    }
                    let name = self.string()?;
                    let value = self.payload(child)?;
                    map.insert(name, value);
                }
                self.depth -= 1;
                Ok(Tag::Compound(map))
            }
            11 => {
                let n = self.length()?;
                let mut v = Vec::with_capacity(n.min(1_000_000));
                for _ in 0..n {
                    v.push(self.int()?);
                }
                Ok(Tag::IntArray(v))
            }
            12 => {
                let n = self.length()?;
                let mut v = Vec::with_capacity(n.min(1_000_000));
                for _ in 0..n {
                    v.push(self.long()?);
                }
                Ok(Tag::LongArray(v))
            }
            _ => Err(format!("unknown NBT tag type {id}")),
        }
    }
}
fn put_string(out: &mut Vec<u8>, value: &str) -> Result<(), String> {
    if value.len() > u16::MAX as usize {
        return Err("NBT string exceeds 65535 bytes".into());
    }
    out.extend_from_slice(&(value.len() as u16).to_le_bytes());
    out.extend_from_slice(value.as_bytes());
    Ok(())
}
fn write_payload(out: &mut Vec<u8>, tag: &Tag, depth: usize) -> Result<(), String> {
    if depth > 128 {
        return Err("NBT nesting exceeds 128 levels".into());
    }
    match tag {
        Tag::Byte(v) => out.push(*v as u8),
        Tag::Short(v) => out.extend_from_slice(&v.to_le_bytes()),
        Tag::Int(v) => out.extend_from_slice(&v.to_le_bytes()),
        Tag::Long(v) => out.extend_from_slice(&v.to_le_bytes()),
        Tag::Float(v) => out.extend_from_slice(&v.to_bits().to_le_bytes()),
        Tag::Double(v) => out.extend_from_slice(&v.to_bits().to_le_bytes()),
        Tag::ByteArray(v) => {
            put_len(out, v.len())?;
            for b in v {
                out.push(*b as u8);
            }
        }
        Tag::String(v) => put_string(out, v)?,
        Tag::List(id, values) => {
            out.push(*id);
            put_len(out, values.len())?;
            if values.iter().any(|v| v.id() != *id) {
                return Err("NBT list contains inconsistent tag types".into());
            }
            for item in values {
                write_payload(out, item, depth + 1)?;
            }
        }
        Tag::Compound(values) => {
            for (name, value) in values {
                out.push(value.id());
                put_string(out, name)?;
                write_payload(out, value, depth + 1)?;
            }
            out.push(0);
        }
        Tag::IntArray(v) => {
            put_len(out, v.len())?;
            for n in v {
                out.extend_from_slice(&n.to_le_bytes());
            }
        }
        Tag::LongArray(v) => {
            put_len(out, v.len())?;
            for n in v {
                out.extend_from_slice(&n.to_le_bytes());
            }
        }
    }
    Ok(())
}
fn put_len(out: &mut Vec<u8>, n: usize) -> Result<(), String> {
    if n > i32::MAX as usize {
        return Err("NBT collection exceeds format limit".into());
    }
    out.extend_from_slice(&(n as i32).to_le_bytes());
    Ok(())
}
