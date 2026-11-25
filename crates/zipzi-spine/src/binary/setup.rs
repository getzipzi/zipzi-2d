use super::*;
pub(super) const TRANSFORM_MIX: [&str; 6] = [
    "mixRotate",
    "mixX",
    "mixY",
    "mixScaleX",
    "mixScaleY",
    "mixShearY",
];
pub(super) const OLD_MIX: [&str; 4] = ["rotateMix", "translateMix", "scaleMix", "shearMix"];
const OFFSETS: [&str; 6] = ["rotation", "x", "y", "scaleX", "scaleY", "shearY"];
impl Decoder<'_> {
    pub(super) fn setup(&mut self, root: &mut Value) -> Result<()> {
        if self.version >= 38 {
            self.input.fields(&mut root["skeleton"], &["x", "y"])?;
        }
        self.input
            .fields(&mut root["skeleton"], &["width", "height"])?;
        if self.version >= 42 {
            self.input
                .fields(&mut root["skeleton"], &["referenceScale"])?;
        }
        self.nonessential = self.input.flag()?;
        if self.nonessential {
            root["skeleton"]["fps"] = json!(self.input.float()?);
            self.input.string()?;
            if self.version >= 37 {
                self.input.string()?;
            }
        }
        if self.version >= 38 {
            self.strings = (0..self.input.count()?)
                .map(|_| self.input.name())
                .collect::<Result<_>>()?;
        }
        for group in BONES..=if self.editor_43 {
            SLOTS
        } else if self.version >= 42 {
            PHYSICS
        } else {
            PATH
        } {
            let mut items = Vec::new();
            for n in 0..self.input.count()? {
                let name = self.input.name()?;
                let mut entry = json!({"name":name});
                match group {
                    BONES => {
                        if n > 0 {
                            entry["parent"] = json!(self.index(BONES)?);
                        }
                        self.input.fields(
                            &mut entry,
                            &["rotation", "x", "y", "scaleX", "scaleY", "shearX", "shearY"],
                        )?;
                        if !self.editor_43 {
                            entry["length"] = json!(self.input.float()?);
                        }
                        entry["inherit"] = json!(self.input.enumeration(&INHERIT)?);
                        if self.editor_43 {
                            entry["length"] = json!(self.input.float()?);
                        }
                        if self.version >= 38 {
                            entry["skin"] = json!(self.input.flag()?);
                        }
                        if self.nonessential {
                            entry["color"] = json!(self.input.color(4)?);
                            if self.version >= 42 {
                                entry["icon"] = json!(self.input.string()?);
                                if self.editor_43 {
                                    self.input
                                        .fields(&mut entry, &["iconSize", "iconRotation"])?;
                                }
                                entry["visible"] = json!(self.input.flag()?);
                            }
                        }
                    }
                    SLOTS => {
                        entry["bone"] = json!(self.index(BONES)?);
                        entry["color"] = json!(self.input.color(4)?);
                        let dark = self.input.color(4)?;
                        if dark != "ffffffff" {
                            entry["dark"] = json!(&dark[2..]);
                        }
                        entry["attachment"] = json!(self.reference()?);
                        entry["blend"] = json!(self
                            .input
                            .enumeration(&["normal", "additive", "multiply", "screen"])?);
                        if self.nonessential && self.version >= 42 {
                            self.input.flag()?;
                        }
                    }
                    _ => {
                        entry["order"] = json!(self.input.varint()?);
                        if self.version >= 38 && (self.version < 42 || group == PATH) {
                            entry["skin"] = json!(self.input.flag()?);
                        }
                        if group == PHYSICS {
                            entry["bone"] = json!(self.index(BONES)?);
                        } else {
                            entry["bones"] = json!(self.indices(BONES)?);
                            entry["target"] =
                                json!(self.index(if group == PATH { SLOTS } else { BONES })?);
                        }
                        match group {
                            IK => self.ik(&mut entry)?,
                            TRANSFORM => self.transform(&mut entry)?,
                            PATH => self.path(&mut entry)?,
                            PHYSICS => self.physics(&mut entry)?,
                            _ => unreachable!(),
                        }
                    }
                }
                self.register(group, name);
                items.push(entry);
            }
            root[GROUPS[group]] = Value::Array(items);
        }
        if self.editor_43 {
            self.constraints43(root)?;
        }
        Ok(())
    }
    fn ik(&mut self, entry: &mut Value) -> Result<()> {
        if self.version >= 42 {
            let flags = self.input.byte()?;
            for (i, k) in ["skin", "bendPositive", "compress", "stretch", "uniform"]
                .iter()
                .enumerate()
            {
                entry[*k] = json!(flags & (1 << i) != 0);
            }
            entry["mix"] = json!(if flags & 32 == 0 {
                0.
            } else if flags & 64 == 0 {
                1.
            } else {
                self.input.float()?
            });
            if flags & 128 != 0 {
                entry["softness"] = json!(self.input.float()?);
            }
        } else {
            entry["mix"] = json!(self.input.float()?);
            if self.version >= 38 {
                entry["softness"] = json!(self.input.float()?);
            }
            entry["bendPositive"] = json!((self.input.byte()? as i8) > 0);
            if self.version >= 37 {
                for k in ["compress", "stretch", "uniform"] {
                    entry[k] = json!(self.input.flag()?);
                }
            }
        }
        Ok(())
    }
    fn transform(&mut self, entry: &mut Value) -> Result<()> {
        if self.version < 42 {
            entry["local"] = json!(self.input.flag()?);
            entry["relative"] = json!(self.input.flag()?);
            self.input.fields(entry, &OFFSETS)?;
            self.input.fields(
                entry,
                if self.version < 40 {
                    &OLD_MIX[..]
                } else {
                    &TRANSFORM_MIX
                },
            )?;
        } else {
            let a = self.input.byte()?;
            entry["skin"] = json!(a & 1 != 0);
            entry["local"] = json!(a & 2 != 0);
            entry["relative"] = json!(a & 4 != 0);
            for (i, k) in OFFSETS[..5].iter().enumerate() {
                if a & (8 << i) != 0 {
                    entry[*k] = json!(self.input.float()?);
                }
            }
            let flags = self.input.byte()?;
            if flags & 1 != 0 {
                entry["shearY"] = json!(self.input.float()?);
            }
            for (i, k) in TRANSFORM_MIX.iter().enumerate() {
                entry[*k] = json!(if flags & (2 << i) != 0 {
                    self.input.float()?
                } else {
                    0.
                });
            }
        }
        Ok(())
    }
    fn path(&mut self, entry: &mut Value) -> Result<()> {
        let (position_mode, spacing_mode, rotate_mode, rotation) = if self.version >= 42 {
            let flags = u32::from(self.input.byte()?);
            (
                flags & 1,
                (flags >> 1) & 3,
                (flags >> 3) & 3,
                flags & 128 != 0,
            )
        } else {
            (
                self.input.varint()?,
                self.input.varint()?,
                self.input.varint()?,
                true,
            )
        };
        entry["positionMode"] = json!(self.input.choice(position_mode, &["fixed", "percent"])?);
        entry["spacingMode"] = json!(self.input.choice(
            spacing_mode,
            &["length", "fixed", "percent", "proportional"]
        )?);
        entry["rotateMode"] = json!(self
            .input
            .choice(rotate_mode, &["tangent", "chain", "chainScale"])?);
        if rotation {
            entry["rotation"] = json!(self.input.float()?);
        }
        self.input.fields(entry, &["position", "spacing"])?;
        self.input.fields(
            entry,
            if self.version < 40 {
                &OLD_MIX[..2]
            } else {
                &TRANSFORM_MIX[..3]
            },
        )
    }
    pub(super) fn physics(&mut self, entry: &mut Value) -> Result<()> {
        let flags = self.input.byte()?;
        entry["skin"] = json!(flags & 1 != 0);
        for (i, k) in ["x", "y", "rotate", "scaleX", "shearX", "limit"]
            .iter()
            .enumerate()
        {
            if flags & (2 << i) != 0 {
                entry[*k] = json!(self.input.float()?);
            }
        }
        entry["fps"] = json!(self.input.byte()?);
        self.input
            .fields(entry, &["inertia", "strength", "damping"])?;
        if flags & 128 != 0 {
            let inv = self.input.float()?;
            if inv <= 0. {
                return Err(self.input.err("invalid inverse mass"));
            }
            entry["mass"] = json!(1. / inv);
        }
        self.input.fields(entry, &["wind", "gravity"])?;
        let flags = self.input.byte()?;
        for (i, k) in [
            "inertiaGlobal",
            "strengthGlobal",
            "dampingGlobal",
            "massGlobal",
            "windGlobal",
            "gravityGlobal",
            "mixGlobal",
        ]
        .iter()
        .enumerate()
        {
            entry[*k] = json!(flags & (1 << i) != 0);
        }
        if flags & 128 != 0 {
            entry["mix"] = json!(self.input.float()?);
        }
        Ok(())
    }
    pub(super) fn event_definitions(&mut self, root: &mut Value) -> Result<()> {
        for _ in 0..self.input.count()? {
            let name = if self.version >= 42 {
                self.input.name()?
            } else {
                self.name_ref()?
            };
            let mut entry = json!({"int":self.input.signed()?,"float":self.input.float()?});
            if let Some(s) = self.input.string()? {
                entry["string"] = json!(s);
            }
            if self.version >= 37 {
                if let Some(s) = self.input.string()?.filter(|s| !s.is_empty()) {
                    entry["audio"] = json!(s);
                    self.input.fields(&mut entry, &["volume", "balance"])?;
                }
            }
            self.register(EVENTS, name.clone());
            self.events.push(entry.clone());
            put(&mut root["events"], &name, entry)?;
        }
        Ok(())
    }
}
