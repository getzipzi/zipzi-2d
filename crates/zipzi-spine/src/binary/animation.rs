use super::{
    setup::{OLD_MIX, TRANSFORM_MIX},
    *,
};
const MODERN_BONES: [&str; 11] = [
    "rotate",
    "translate",
    "translatex",
    "translatey",
    "scale",
    "scalex",
    "scaley",
    "shear",
    "shearx",
    "sheary",
    "inherit",
];

fn replace_timeline(track: &mut Value, mut keys: Value) {
    // Hold the replacement's final value through any later end time it supersedes.
    if let Some(previous_end) = track.as_array().and_then(|frames| frames.last()) {
        let frames = keys.as_array_mut().expect("decoded timeline keys");
        let last = frames.last().expect("decoded nonempty timeline");
        if previous_end["time"].as_f64().unwrap() > last["time"].as_f64().unwrap() {
            let mut hold = last.clone();
            hold["time"] = previous_end["time"].clone();
            frames.push(hold);
        }
    }
    *track = keys;
}

impl Decoder<'_> {
    fn curve(&mut self, key: &mut Value, axes: usize) -> Result<()> {
        match self.input.byte()? {
            0 => {}
            1 => key["curve"] = json!("stepped"),
            2 => key["curve"] = json!(self.input.floats(4 * axes)?),
            _ => return Err(self.input.err("invalid curve type")),
        }
        Ok(())
    }
    fn frames(
        &mut self,
        count: usize,
        axes: usize,
        mut values: impl FnMut(&mut Self, &mut Value) -> Result<()>,
    ) -> Result<Value> {
        if count == 0 {
            return Err(self.input.err("empty timeline"));
        }
        if self.version >= 40 && axes > 0 {
            self.input.varint()?;
        }
        let mut keys = Vec::new();
        for idx in 0..count {
            let mut key = json!({"time":self.input.float()?});
            values(self, &mut key)?;
            if axes > 0 {
                if self.version >= 40 {
                    if let Some(prev) = keys.last_mut() {
                        self.curve(prev, axes)?;
                    }
                } else if idx + 1 < count {
                    self.curve(&mut key, 1)?;
                }
            }
            keys.push(key);
        }
        Ok(Value::Array(keys))
    }
    fn numeric(&mut self, count: usize, fields: &[&str]) -> Result<Value> {
        self.frames(count, fields.len(), |decoder, key| {
            decoder.input.fields(key, fields)
        })
    }
    fn slot_track(&mut self, id: u32, count: usize) -> Result<(&'static str, Value)> {
        let kind = self.input.choice(
            id,
            if self.version < 40 {
                &["attachment", "color", "twoColor"][..]
            } else {
                &["attachment", "rgba", "rgb", "rgba2", "rgb2", "alpha"]
            },
        )?;
        let axes = match kind {
            "attachment" => 0,
            "color" | "rgba" => 4,
            "rgb" => 3,
            "alpha" => 1,
            "twoColor" | "rgba2" => 7,
            _ => 6,
        };
        let mut last_time = 0.;
        let frames = self.frames(count, axes, |decoder, key| {
            match kind {
                "attachment" => {
                    let time = key["time"].as_f64().expect("decoded timeline time");
                    if time < last_time {
                        return Err(decoder
                            .input
                            .err("unordered or negative attachment key time"));
                    }
                    last_time = time;
                    key["name"] = json!(decoder.reference()?);
                }
                "alpha" => key["value"] = json!(f32::from(decoder.input.byte()?) / 255.),
                "color" | "rgba" | "rgb" => key["color"] = json!(decoder.input.color(axes)?),
                _ => {
                    key["light"] = json!(decoder.input.color(axes - 3)?);
                    if decoder.version < 40 {
                        decoder.input.byte()?;
                    }
                    key["dark"] = json!(decoder.input.color(3)?);
                }
            }
            Ok(())
        })?;
        Ok((kind, frames))
    }
    fn slot_tracks(&mut self, animation: &mut Value) -> Result<()> {
        let mut slots = serde_json::Map::new();
        for _ in 0..self.input.count()? {
            let tracks = slots.entry(self.index(SLOTS)?).or_insert_with(|| json!({}));
            for _ in 0..self.input.count()? {
                let id = u32::from(self.input.byte()?);
                let count = self.input.count()?;
                let (kind, keys) = self.slot_track(id, count)?;
                if kind != "attachment" && !(self.version == 38 && kind == "color") {
                    put(tracks, kind, keys)?;
                    continue;
                }
                // Setup-based playback applies these tracks in stream order. Spine 3.8's
                // base color blend also restores setup color before the last track's first key.
                replace_timeline(&mut tracks[kind], keys);
            }
        }
        if !slots.is_empty() {
            animation["slots"] = Value::Object(slots);
        }
        Ok(())
    }
    fn ik_keys(&mut self, count: usize) -> Result<Value> {
        if self.version >= 40 {
            self.input.varint()?;
        }
        let mut keys = Vec::new();
        for index in 0..count {
            let mut key = json!({});
            if self.version >= 42 {
                let flags = self.input.byte()?;
                key["time"] = json!(self.input.float()?);
                key["mix"] = json!(if flags & 1 == 0 {
                    0.
                } else if flags & 2 == 0 {
                    1.
                } else {
                    self.input.float()?
                });
                if flags & 4 != 0 {
                    key["softness"] = json!(self.input.float()?);
                }
                for (j, field) in ["bendPositive", "compress", "stretch"].iter().enumerate() {
                    key[*field] = json!(flags & (8 << j) != 0);
                }
                if let Some(prev) = keys.last_mut() {
                    let prev: &mut Value = prev;
                    if flags & 64 != 0 {
                        prev["curve"] = json!("stepped");
                    } else if flags & 128 != 0 {
                        prev["curve"] = json!(self.input.floats(8)?);
                    }
                }
            } else {
                self.input.fields(&mut key, &["time", "mix"])?;
                if self.version >= 38 {
                    key["softness"] = json!(self.input.float()?);
                }
                if self.version >= 40 {
                    if let Some(prev) = keys.last_mut() {
                        self.curve(prev, 2)?;
                    }
                }
                key["bendPositive"] = json!((self.input.byte()? as i8) > 0);
                if self.version >= 37 {
                    key["compress"] = json!(self.input.flag()?);
                    key["stretch"] = json!(self.input.flag()?);
                }
                if self.version < 40 && index + 1 < count {
                    self.curve(&mut key, 1)?;
                }
            }
            keys.push(key);
        }
        Ok(Value::Array(keys))
    }
    pub(super) fn animation(&mut self) -> Result<Value> {
        let mut animation = json!({});
        if self.version >= 40 {
            self.input.varint()?;
        }
        self.slot_tracks(&mut animation)?;
        self.bone_tracks(&mut animation)?;
        for group in [IK, TRANSFORM, PATH, PHYSICS, SLIDER] {
            if group == SLIDER && !self.editor_43 {
                break;
            }
            if group == PHYSICS && self.version < 42 {
                break;
            }
            for _ in 0..self.input.count()? {
                let name = if group == PHYSICS {
                    match self.input.varint()? {
                        0 => String::new(),
                        x => self.track_target(group, (x - 1) as usize)?,
                    }
                } else {
                    let index = self.input.varint()? as usize;
                    self.track_target(group, index)?
                };
                let dest = &mut animation[GROUPS[group]];
                if group == IK || group == TRANSFORM {
                    let count = self.input.count()?;
                    let keys = if group == IK {
                        self.ik_keys(count)?
                    } else {
                        self.numeric(
                            count,
                            if self.version < 40 {
                                &OLD_MIX[..]
                            } else {
                                &TRANSFORM_MIX
                            },
                        )?
                    };
                    put(dest, &name, keys)?;
                    continue;
                }
                let mut tracks = json!({});
                for _ in 0..self.input.count()? {
                    let id = u32::from(self.input.byte()?);
                    let count = self.input.count()?;
                    let (kind, keys) = match group {
                        PATH => {
                            let kind = self.input.choice(id, &["position", "spacing", "mix"])?;
                            let keys = if id == 2 {
                                self.numeric(
                                    count,
                                    if self.version < 40 {
                                        &OLD_MIX[..2]
                                    } else {
                                        &TRANSFORM_MIX[..3]
                                    },
                                )?
                            } else {
                                self.numeric(
                                    count,
                                    &[if self.version < 40 { kind } else { "value" }],
                                )?
                            };
                            (kind, keys)
                        }
                        SLIDER => {
                            let kind = self.input.choice(id, &["time", "mix"])?;
                            (kind, self.numeric(count, &["value"])?)
                        }
                        PHYSICS => {
                            let kind = self.input.choice(
                                id,
                                &[
                                    "inertia", "strength", "damping", "", "mass", "wind",
                                    "gravity", "mix", "reset",
                                ],
                            )?;
                            if kind.is_empty() {
                                return Err(self.input.err("unknown physics timeline"));
                            }
                            let keys = if kind == "reset" {
                                self.frames(count, 0, |_, _| Ok(()))?
                            } else {
                                self.numeric(count, &["value"])?
                            };
                            (kind, keys)
                        }
                        _ => unreachable!(),
                    };
                    put(&mut tracks, kind, keys)?;
                }
                put(dest, &name, tracks)?;
            }
        }
        self.attachment_tracks(&mut animation)?;
        let mut draw = Vec::new();
        for _ in 0..self.input.count()? {
            let time = self.input.float()?;
            let mut offsets = Vec::new();
            for _ in 0..self.input.count()? {
                offsets
                    .push(json!({"slot":self.index(SLOTS)?,"offset":self.input.varint()? as i32}));
            }
            draw.push(json!({"time":time,"offsets":offsets}));
        }
        if !draw.is_empty() {
            animation["drawOrder"] = Value::Array(draw);
        }
        if self.editor_43 && self.input.count()? != 0 {
            return Err(feature("drawOrderFolder timeline"));
        }
        let mut events = Vec::new();
        for _ in 0..self.input.count()? {
            let time = self.input.float()?;
            let count = self.input.varint()? as usize;
            let name = self.lookup(EVENTS, count)?;
            let mut key = json!({"name":name,"time":time,"int":self.input.signed()?,"float":self.input.float()?});
            if self.version >= 42 || self.input.flag()? {
                if let Some(s) = self.input.string()? {
                    key["string"] = json!(s);
                }
            }
            if self.events[count].get("audio").is_some() {
                self.input.fields(&mut key, &["volume", "balance"])?;
            }
            events.push(key);
        }
        if !events.is_empty() {
            animation["events"] = Value::Array(events);
        }
        if self.editor_43 && self.nonessential {
            self.input.take(4)?;
        }
        Ok(animation)
    }
    fn bone_tracks(&mut self, animation: &mut Value) -> Result<()> {
        for _ in 0..self.input.count()? {
            let name = self.index(BONES)?;
            let mut tracks = json!({});
            for _ in 0..self.input.count()? {
                let id = u32::from(self.input.byte()?);
                let kind = self.input.choice(
                    id,
                    if self.version < 40 {
                        &["rotate", "translate", "scale", "shear"][..]
                    } else {
                        &MODERN_BONES
                    },
                )?;
                let count = self.input.count()?;
                let keys = match kind {
                    "inherit" => self.frames(count, 0, |decoder, key| {
                        key["inherit"] = json!(decoder.input.enumeration(&INHERIT)?);
                        Ok(())
                    })?,
                    "translate" | "scale" | "shear" => self.numeric(count, &["x", "y"])?,
                    "rotate" if self.version < 40 => self.numeric(count, &["angle"])?,
                    _ => self.numeric(count, &["value"])?,
                };
                put(&mut tracks, kind, keys)?;
            }
            put(&mut animation["bones"], &name, tracks)?;
        }
        Ok(())
    }
    fn attachment_tracks(&mut self, animation: &mut Value) -> Result<()> {
        for _ in 0..self.input.count()? {
            let skin = self.index(SKINS)?;
            for _ in 0..self.input.count()? {
                let slot = self.index(SLOTS)?;
                for _ in 0..self.input.count()? {
                    let name = self.name_ref()?;
                    let id = if self.version >= 41 {
                        self.input.byte()?
                    } else {
                        0
                    };
                    let count = self.input.count()?;
                    let keys = match id {
                        0 => {
                            if self.version == 38 && count == 0 {
                                return Err(self.input.err("empty deform timeline"));
                            }
                            if self.version >= 40 {
                                self.input.varint()?;
                            }
                            let mut keys = Vec::new();
                            let mut last_time = 0.;
                            for index in 0..count {
                                let time = self.input.float()?;
                                if self.version == 38 && time < last_time {
                                    return Err(self
                                        .input
                                        .err("unordered or negative deform key time"));
                                }
                                last_time = time;
                                let mut key = json!({"time":time});
                                if self.version >= 40 {
                                    if let Some(prev) = keys.last_mut() {
                                        self.curve(prev, 1)?;
                                    }
                                }
                                let length = self.input.count()?;
                                if length > 0 {
                                    key["offset"] = json!(self.input.varint()?);
                                    key["vertices"] = json!(self.input.floats(length)?);
                                }
                                if self.version < 40 && index + 1 < count {
                                    self.curve(&mut key, 1)?;
                                }
                                keys.push(key);
                            }
                            Value::Array(keys)
                        }
                        1 => self.frames(count, 0, |decoder, key| {
                            let packed =
                                i32::from_be_bytes(decoder.input.take(4)?.try_into().unwrap());
                            key["mode"] = json!(decoder.input.choice(
                                (packed & 15) as u32,
                                &[
                                    "hold",
                                    "once",
                                    "loop",
                                    "pingpong",
                                    "onceReverse",
                                    "loopReverse",
                                    "pingpongReverse"
                                ]
                            )?);
                            key["index"] = json!(packed >> 4);
                            key["delay"] = json!(decoder.input.float()?);
                            Ok(())
                        })?,
                        _ => return Err(self.input.err("unknown attachment timeline")),
                    };
                    if self.version == 38 {
                        // Spine 3.8 applies deform tracks in stream order on its base
                        // layer. The later track overwrites the earlier pose and clears
                        // it before its first key, but both tracks contribute duration.
                        replace_timeline(&mut animation["deform"][&skin][&slot][&name], keys);
                    } else if self.version < 40 {
                        put(&mut animation["deform"][&skin][&slot], &name, keys)?;
                    } else {
                        put(
                            &mut animation["attachments"][&skin][&slot][&name],
                            if id == 0 { "deform" } else { "sequence" },
                            keys,
                        )?;
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_color_track(data: &mut Vec<u8>, keys: &[(f32, [u8; 4])]) {
        data.extend([1, keys.len() as u8]);
        for (index, &(time, color)) in keys.iter().enumerate() {
            data.extend(time.to_be_bytes());
            data.extend(color);
            if index + 1 < keys.len() {
                data.push(0); // linear curve
            }
        }
    }

    #[test]
    fn spine_38_repeated_slot_colors_follow_base_playback_order() {
        use zipzi_core::state::{DocumentState, OwnedDocument};

        let mut data = b"\x00\x073.8.99".to_vec(); // empty hash, version
        data.extend([0; 18]); // bounds, nonessential flag, string table size
        data.extend(b"\x01\x05root");
        for value in [0_f32, 0., 0., 1., 1., 0., 0., 0.] {
            data.extend(value.to_be_bytes());
        }
        data.extend([0, 0]); // inherit mode and skin-required flag
        data.extend(b"\x01\x05slot\x00"); // one slot on the root bone
        data.extend([255, 255, 255, 0, 255, 255, 255, 255, 0, 0]); // colors, attachment, blend
        data.extend([0; 6]); // constraints, skins and events
        data.extend(b"\x01\x05fade\x02\x00\x02"); // one animation, two slot blocks
        write_color_track(&mut data, &[(0., [255, 0, 0, 255]), (4., [255, 0, 0, 255])]);
        write_color_track(&mut data, &[(0.5, [255, 255, 0, 255])]);
        data.extend([0, 1]); // another block for the same slot
        write_color_track(&mut data, &[(1., [0, 255, 0, 255]), (2., [0, 0, 255, 0])]);
        data.extend([0; 7]); // bones, constraints, deforms, draw order and events

        let mut document = OwnedDocument {
            id: uuid::Uuid::new_v4().to_string(),
            ..Default::default()
        };
        let part = uuid::Uuid::new_v4().to_string();
        document.parts.push(zipzi_core::Part {
            id: part.clone(),
            runtime_id: "actor".into(),
            ..Default::default()
        });
        let mut builder = DocumentState::from_owned(document).unwrap().builder();
        let clips =
            crate::import_animation(&mut builder, part.into(), data, &Default::default()).unwrap();
        let clip = &clips["fade"];
        let slot = &clip.document().rig().unwrap().slots[0];
        assert_eq!(clip.duration(), 4.);
        for (time, expected) in [
            (0., [1., 1., 1., 0.]),
            (0.75, [1., 1., 1., 0.]),
            (1., [0., 1., 0., 1.]),
            (1.5, [0., 0.5, 0.5, 0.5]),
            (2., [0., 0., 1., 0.]),
            (4., [0., 0., 1., 0.]),
        ] {
            let sample = clip.sample(time).unwrap();
            let color = sample
                .channels
                .colors
                .get(&slot.id)
                .copied()
                .unwrap_or(slot.color);
            assert_eq!(color, expected, "{time}s");
        }
    }

    fn write_attachment_track(data: &mut Vec<u8>, keys: &[(f32, u8)]) {
        data.extend([0, keys.len() as u8]);
        for &(time, attachment) in keys {
            data.extend(time.to_be_bytes());
            data.push(attachment);
        }
    }

    #[test]
    fn repeated_attachment_tracks_keep_the_final_track_and_original_duration() {
        let mut data = vec![3, 2, 0, 2]; // timelines, slot blocks, slot 0, two tracks
        write_attachment_track(&mut data, &[(0., 1), (4., 1)]);
        write_attachment_track(&mut data, &[(0.5, 1)]);
        data.extend([0, 1]); // slot 0, one more track
        write_attachment_track(&mut data, &[(1., 2), (2., 0)]);
        data.extend([0; 8]); // remaining groups and timelines

        let mut decoder = Decoder {
            editor_43: false,
            constraints: vec![],
            ordered_properties: Default::default(),
            input: Input {
                bytes: &data,
                pos: 0,
            },
            version: 42,
            nonessential: false,
            strings: vec!["old".into(), "new".into()],
            names: Default::default(),
            events: vec![],
        };
        decoder.register(SLOTS, "slot".into());

        let animation = decoder.animation().unwrap();
        assert_eq!(decoder.input.pos, data.len());
        assert_eq!(
            animation["slots"]["slot"]["attachment"],
            json!([
                {"time": 1., "name": "new"},
                {"time": 2., "name": null},
                {"time": 4., "name": null},
            ])
        );
    }

    fn write_deform_track(data: &mut Vec<u8>, keys: &[(f32, f32)]) {
        data.extend([1, keys.len() as u8]); // attachment name reference, key count
        for (index, &(time, value)) in keys.iter().enumerate() {
            data.extend(time.to_be_bytes());
            data.extend([1, 2]); // one coordinate at offset 2
            data.extend(value.to_be_bytes());
            if index + 1 < keys.len() {
                data.push(1); // stepped curve
            }
        }
    }

    #[test]
    fn spine_38_repeated_deforms_keep_the_last_track_and_original_duration() {
        let mut data = vec![1, 0, 2, 0, 2]; // skin count, skin, slot blocks, slot, track count
        write_deform_track(&mut data, &[(0., 10.), (4., 20.)]);
        write_deform_track(&mut data, &[(0.5, 30.)]);
        data.extend([0, 1]); // another block for the same slot
        write_deform_track(&mut data, &[(1., 40.), (2., 50.)]);

        let mut decoder = Decoder {
            editor_43: false,
            constraints: vec![],
            ordered_properties: Default::default(),
            input: Input {
                bytes: &data,
                pos: 0,
            },
            version: 38,
            nonessential: false,
            strings: vec!["mesh".into()],
            names: Default::default(),
            events: vec![],
        };
        decoder.register(SKINS, "default".into());
        decoder.register(SLOTS, "slot".into());
        let mut animation = json!({});
        decoder.attachment_tracks(&mut animation).unwrap();
        assert_eq!(decoder.input.pos, data.len());
        assert_eq!(
            animation["deform"]["default"]["slot"]["mesh"],
            json!([
                {"time": 1., "offset": 2, "vertices": [40.], "curve": "stepped"},
                {"time": 2., "offset": 2, "vertices": [50.]},
                {"time": 4., "offset": 2, "vertices": [50.]},
            ])
        );
    }
}
