//! Checked reader for Spine's versioned, big-endian skeleton stream.
use super::compat;
use serde_json::{json, Value};
use zipzi_core::Status;
mod setup;
mod v43;
use v43::feature;
mod animation;
mod attachments;

type Result<T> = std::result::Result<T, Status>;
const BONES: usize = 0;
const SLOTS: usize = 1;
const IK: usize = 2;
const TRANSFORM: usize = 3;
const PATH: usize = 4;
const PHYSICS: usize = 5;
const SLIDER: usize = 6;
const SKINS: usize = 7;
const EVENTS: usize = 8;
const INHERIT: [&str; 5] = [
    "normal",
    "onlyTranslation",
    "noRotationOrReflection",
    "noScale",
    "noScaleOrReflection",
];
const GROUPS: [&str; 7] = [
    "bones",
    "slots",
    "ik",
    "transform",
    "path",
    "physics",
    "slider",
];

#[derive(Clone, Copy)]
struct Input<'a> {
    bytes: &'a [u8],
    pos: usize,
}
impl<'a> Input<'a> {
    fn err(&self, msg: &str) -> Status {
        Status::error("INVALID_SPINE_BINARY", format!("byte {}: {msg}", self.pos))
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self
            .pos
            .checked_add(n)
            .ok_or_else(|| self.err("invalid length"))?;
        let bytes = self
            .bytes
            .get(self.pos..end)
            .ok_or_else(|| self.err("unexpected end of stream"))?;
        self.pos = end;
        Ok(bytes)
    }
    fn byte(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }
    fn float(&mut self) -> Result<f32> {
        let bytes = self.take(4)?.try_into().unwrap();
        let f = f32::from_be_bytes(bytes);
        if !f.is_finite() {
            return Err(self.err("non-finite float"));
        }
        Ok(f)
    }
    fn varint(&mut self) -> Result<u32> {
        let mut value = 0;
        for shift in [0, 7, 14, 21, 28] {
            let b = self.byte()?;
            if shift == 28 && b > 15 {
                return Err(self.err("varint overflow"));
            }
            value |= u32::from(b & 127) << shift;
            if b < 128 {
                return Ok(value);
            }
        }
        Err(self.err("unterminated varint"))
    }
    fn signed(&mut self) -> Result<i32> {
        let v = self.varint()?;
        Ok((v >> 1) as i32 ^ -((v & 1) as i32))
    }
    fn count(&mut self) -> Result<usize> {
        let n = self.varint()? as usize;
        if n > self.bytes.len() - self.pos {
            return Err(self.err("count exceeds remaining bytes"));
        }
        Ok(n)
    }
    fn string(&mut self) -> Result<Option<String>> {
        let n = self.varint()?;
        if n == 0 {
            return Ok(None);
        }
        let s = self.take((n - 1) as usize)?;
        Ok(Some(
            std::str::from_utf8(s)
                .map_err(|_| self.err("invalid UTF-8 string"))?
                .to_owned(),
        ))
    }
    fn name(&mut self) -> Result<String> {
        self.string()?.ok_or_else(|| self.err("missing name"))
    }
    fn flag(&mut self) -> Result<bool> {
        match self.byte()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(self.err("invalid boolean")),
        }
    }
    fn floats(&mut self, n: usize) -> Result<Vec<f32>> {
        (0..n).map(|_| self.float()).collect()
    }
    fn fields(&mut self, o: &mut Value, names: &[&str]) -> Result<()> {
        for name in names {
            o[*name] = json!(self.float()?);
        }
        Ok(())
    }
    fn color(&mut self, n: usize) -> Result<String> {
        use std::fmt::Write;
        let mut s = String::new();
        for b in self.take(n)? {
            write!(s, "{b:02x}").unwrap();
        }
        Ok(s)
    }
    fn choice(&self, n: u32, set: &[&'static str]) -> Result<&'static str> {
        set.get(n as usize)
            .copied()
            .ok_or_else(|| self.err("unknown enumeration value"))
    }
    fn enumeration(&mut self, set: &[&'static str]) -> Result<&'static str> {
        let v = self.varint()?;
        self.choice(v, set)
    }
}
struct Decoder<'a> {
    editor_43: bool,
    constraints: Vec<(usize, String)>,
    ordered_properties: std::collections::HashMap<String, super::properties::Properties>,
    input: Input<'a>,
    version: u8,
    nonessential: bool,
    strings: Vec<String>,
    names: [Vec<String>; 9],
    events: Vec<Value>,
}
impl Decoder<'_> {
    fn reference(&mut self) -> Result<Option<String>> {
        if self.version < 38 {
            return self.input.string();
        }
        let n = self.input.varint()?;
        if n == 0 {
            return Ok(None);
        }
        Ok(Some(
            self.strings
                .get((n - 1) as usize)
                .ok_or_else(|| self.input.err("invalid string reference"))?
                .clone(),
        ))
    }
    fn name_ref(&mut self) -> Result<String> {
        self.reference()?
            .ok_or_else(|| self.input.err("missing string reference"))
    }
    fn lookup(&self, group: usize, n: usize) -> Result<String> {
        self.names[group]
            .get(n)
            .cloned()
            .ok_or_else(|| self.input.err("index outside referenced table"))
    }
    fn index(&mut self, group: usize) -> Result<String> {
        let n = self.input.varint()? as usize;
        self.lookup(group, n)
    }
    fn register(&mut self, group: usize, name: String) {
        self.names[group].push(name);
    }
    fn indices(&mut self, group: usize) -> Result<Vec<String>> {
        (0..self.input.count()?)
            .map(|_| self.index(group))
            .collect()
    }
}
fn header(bytes: &[u8]) -> Result<(Input<'_>, String, u8)> {
    let mut unsupported = None;
    for modern in [true, false] {
        let mut input = Input { bytes, pos: 0 };
        if modern {
            if input.take(8).is_err() {
                continue;
            }
        } else if input.string().is_err() {
            continue;
        }
        if let Ok(Some(version)) = input.string() {
            if let Ok(minor_version) = compat::version(&version) {
                if modern == (minor_version >= 40) {
                    return Ok((input, version, minor_version));
                }
            } else if version.starts_with(|c: char| c.is_ascii_digit()) && version.contains('.') {
                unsupported = Some(version);
            }
        }
    }
    Err(unsupported.map_or_else(
        || Input { bytes, pos: 0 }.err("unrecognized skeleton header"),
        |version| Status::error("UNSUPPORTED_SPINE_VERSION", version),
    ))
}
pub(super) fn version(bytes: &[u8]) -> Result<u8> {
    header(bytes).map(|(_, _, version)| version)
}

pub(super) fn decode(bytes: &[u8]) -> Result<String> {
    let (input, version, minor_version) = header(bytes)?;
    if minor_version == 43 {
        // The converter also writes 4.2-layout streams bearing a 4.3 version.
        // Require complete, validated consumption before accepting either layout.
        match read(input, &version, minor_version, true) {
            Ok(json) => return Ok(json),
            Err(error) => return read(input, &version, minor_version, false).map_err(|_| error),
        }
    }
    read(input, &version, minor_version, false)
}
fn read(input: Input<'_>, version: &str, minor_version: u8, editor_43: bool) -> Result<String> {
    let mut decoder = Decoder {
        input,
        version: minor_version,
        editor_43,
        constraints: vec![],
        ordered_properties: Default::default(),
        nonessential: false,
        strings: Vec::new(),
        names: Default::default(),
        events: Vec::new(),
    };
    let mut root = json!({"skeleton":{"spine":version}});
    decoder.setup(&mut root)?;
    decoder.skins(&mut root)?;
    decoder.event_definitions(&mut root)?;
    // The trailing slider targets use stream order, independent of the
    // object order selected by the normalized JSON representation.
    let mut animations = Vec::new();
    for _ in 0..decoder.input.count()? {
        let name = decoder.input.name()?;
        animations.push(name.clone());
        let clip = decoder.animation()?;
        put(&mut root["animations"], &name, clip)?;
    }
    if editor_43 {
        for (i, (kind, _)) in decoder.constraints.iter().enumerate() {
            if *kind == SLIDER {
                let index = decoder.input.varint()? as usize;
                let name = animations
                    .get(index)
                    .ok_or_else(|| decoder.input.err("invalid slider animation index"))?;
                root["constraints"][i]["animation"] = json!(name);
            }
        }
    }
    if decoder.input.pos != decoder.input.bytes.len() {
        return Err(decoder.input.err("trailing data"));
    }
    if editor_43 {
        super::properties::encode(root, decoder.ordered_properties)
    } else {
        compat::upgrade(root, minor_version)
    }
}
fn put(map: &mut Value, name: &str, value: Value) -> Result<()> {
    if map.get(name).is_some() {
        return Err(super::regions::invalid(name, "duplicate binary entry"));
    }
    map[name] = value;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    const LEGACY: &[u8] = include_bytes!("../../../fixtures/spine_compat/reach-3.5.skel");
    const PACKED: &[u8] = include_bytes!("../../../fixtures/spine_compat/reach-4.2.skel");
    #[test]
    fn reads_editor_43_nonessential_bone_icon_transform() {
        let mut data = vec![0; 8]; // hash
        data.extend_from_slice(b"\x074.3.26");
        data.extend([0; 20]); // bounds and reference scale
        data.push(1); // nonessential data
        data.extend(30f32.to_be_bytes());
        data.extend([0, 0, 0, 1]); // image path, audio path, strings, bones
        data.extend_from_slice(b"\x05root");
        for value in [0f32, 0., 0., 1., 1., 0., 0.] {
            data.extend(value.to_be_bytes());
        }
        data.extend([0; 6]); // inherit, length, skin
        data.extend([255; 4]);
        data.extend_from_slice(b"\x03ik");
        data.extend(2.5f32.to_be_bytes());
        data.extend((-35f32).to_be_bytes());
        data.push(1); // visible
        data.extend([0; 6]); // slots, constraints, default skin, skins, events, animations
        let source: Value = serde_json::from_str(&decode(&data).unwrap()).unwrap();
        let bone = &source["bones"][0];
        assert_eq!(bone["icon"], "ik");
        assert_eq!(bone["iconSize"], 2.5);
        assert_eq!(bone["iconRotation"].as_f64(), Some(-35.));
    }

    #[test]
    fn malformed_streams_are_rejected_without_partial_success() {
        for data in [LEGACY, PACKED] {
            for end in 0..data.len() {
                assert!(
                    decode(&data[..end]).is_err(),
                    "accepted truncated skeleton at {end}"
                );
            }
            let mut extra = data.to_vec();
            extra.push(0);
            assert!(decode(&extra).is_err());
        }
        let mut overflow = Input {
            bytes: &[0x80, 0x80, 0x80, 0x80, 0x10],
            pos: 0,
        };
        assert!(overflow.varint().is_err());
    }
}
