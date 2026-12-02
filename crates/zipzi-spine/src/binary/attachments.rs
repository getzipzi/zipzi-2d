use super::*;
impl Decoder<'_> {
    pub(super) fn skins(&mut self, r: &mut Value) -> Result<()> {
        let default = self.skin(true)?;
        let mut skins = Vec::new();
        if default["attachments"]
            .as_object()
            .is_some_and(|a| !a.is_empty())
        {
            self.register(SKINS, "default".into());
            skins.push(default);
        }
        for _ in 0..self.input.count()? {
            let skin = self.skin(false)?;
            self.register(SKINS, skin["name"].as_str().unwrap().into());
            skins.push(skin);
        }
        for skin in &mut skins {
            for slot in skin["attachments"].as_object_mut().unwrap().values_mut() {
                for a in slot.as_object_mut().unwrap().values_mut() {
                    if let Some(index) = a["skin"].as_u64() {
                        a["skin"] = json!(self.lookup(SKINS, index as usize)?);
                    }
                }
            }
        }
        r["skins"] = Value::Array(skins);
        Ok(())
    }
    fn skin(&mut self, default: bool) -> Result<Value> {
        let name = if default {
            "default".into()
        } else if self.version >= 42 {
            self.input.name()?
        } else {
            self.name_ref()?
        };
        let mut skin = json!({"name":name,"attachments":{}});
        if !default && self.version >= 38 {
            if self.version >= 42 && self.nonessential {
                self.input.take(4)?;
            }
            if self.editor_43 {
                skin["bones"] = json!(self.indices(BONES)?);
                for _ in 0..self.input.count()? {
                    let n = self.input.varint()? as usize;
                    let (group, name) = self
                        .constraints
                        .get(n)
                        .ok_or_else(|| self.input.err("unknown skin constraint"))?;
                    if skin[GROUPS[*group]].is_null() {
                        skin[GROUPS[*group]] = json!([]);
                    }
                    skin[GROUPS[*group]]
                        .as_array_mut()
                        .unwrap()
                        .push(json!(name));
                }
            } else {
                for group in [BONES, IK, TRANSFORM, PATH, PHYSICS] {
                    if group != PHYSICS || self.version >= 42 {
                        skin[GROUPS[group]] = json!(self.indices(group)?);
                    }
                }
            }
        }
        for _ in 0..self.input.count()? {
            let slot = self.index(SLOTS)?;
            let mut items = json!({});
            for _ in 0..self.input.count()? {
                let key = self.name_ref()?;
                let a = self.attachment()?;
                put(&mut items, &key, a)?;
            }
            put(&mut skin["attachments"], &slot, items)?;
        }
        Ok(skin)
    }
    fn sequence(&mut self, attachment: &mut Value, enabled: bool) -> Result<()> {
        if enabled {
            attachment["sequence"] = json!({"count":self.input.varint()?,"start":self.input.varint()?,"digits":self.input.varint()?,"setup":self.input.varint()?});
        }
        Ok(())
    }
    fn vertices(&mut self, n: usize, weighted: bool) -> Result<Value> {
        if !weighted {
            return Ok(json!(self.input.floats(n * 2)?));
        }
        let packed_count = if self.editor_43 {
            Some(self.input.varint()? as usize)
        } else {
            None
        };
        let mut consumed = 0;
        let mut data = Vec::new();
        for _ in 0..n {
            let count = self.input.count()?;
            consumed += count + 1;
            data.push(json!(count));
            for _ in 0..count {
                let bone = self.input.varint()?;
                if bone as usize >= self.names[BONES].len() {
                    return Err(self.input.err("invalid influence bone"));
                }
                data.push(json!(bone));
                for _ in 0..3 {
                    data.push(json!(self.input.float()?));
                }
            }
        }
        if packed_count.is_some_and(|size| size != consumed) {
            return Err(self.input.err("weighted vertex count mismatch"));
        }
        Ok(Value::Array(data))
    }
    fn indices_array(&mut self, n: usize) -> Result<Value> {
        let mut list = Vec::new();
        for _ in 0..n {
            list.push(if self.version >= 42 {
                self.input.varint()?
            } else {
                u16::from_be_bytes(self.input.take(2)?.try_into().unwrap()).into()
            });
        }
        Ok(json!(list))
    }
    fn attachment(&mut self) -> Result<Value> {
        let packed = self.version >= 42;
        let mut attachment = json!({});
        let (kind, flags, name) = if packed {
            let flags = self.input.byte()?;
            (
                flags & 7,
                flags,
                if flags & 8 != 0 {
                    self.reference()?
                } else {
                    None
                },
            )
        } else {
            let name = self.reference()?;
            (self.input.byte()?, 0, name)
        };
        if let Some(skin) = name.filter(|skin| !skin.is_empty()) {
            attachment["name"] = json!(skin);
        }
        attachment["type"] = json!(self.input.choice(
            kind.into(),
            &[
                "region",
                "boundingbox",
                "mesh",
                "linkedmesh",
                "path",
                "point",
                "clipping"
            ]
        )?);
        if matches!(kind, 0 | 2 | 3) {
            if !packed || flags & 16 != 0 {
                if let Some(skin) = self.reference()?.filter(|skin| !skin.is_empty()) {
                    attachment["path"] = json!(skin);
                }
            }
            if (packed && flags & 32 != 0) || (!packed && kind != 0) {
                attachment["color"] = json!(self.input.color(4)?);
            }
            self.sequence(&mut attachment, packed && flags & 64 != 0)?;
        }
        match kind {
            0 => {
                if !packed || flags & 128 != 0 {
                    attachment["rotation"] = json!(self.input.float()?);
                }
                self.input.fields(
                    &mut attachment,
                    &["x", "y", "scaleX", "scaleY", "width", "height"],
                )?;
                if !packed {
                    attachment["color"] = json!(self.input.color(4)?);
                }
            }
            2 => {
                let hull = if packed {
                    self.input.varint()? as usize
                } else {
                    0
                };
                let n = self.input.count()?;
                if packed {
                    attachment["vertices"] = self.vertices(n, flags & 128 != 0)?;
                }
                attachment["uvs"] = json!(self.input.floats(n * 2)?);
                let nt = if packed {
                    (n * 2)
                        .checked_sub(hull + 2)
                        .ok_or_else(|| self.input.err("invalid mesh hull"))?
                        * 3
                } else {
                    self.input.count()?
                };
                attachment["triangles"] = self.indices_array(nt)?;
                attachment["hull"] = if packed {
                    json!(hull)
                } else {
                    let weighted = self.input.flag()?;
                    attachment["vertices"] = self.vertices(n, weighted)?;
                    json!(self.input.varint()?)
                };
            }
            3 => {
                if self.editor_43 {
                    attachment["slot"] = json!(self.index(SLOTS)?);
                }
                if packed {
                    attachment["skin"] = json!(self.input.varint()?);
                } else if let Some(skin) = self.reference()? {
                    attachment["skin"] = json!(skin);
                }
                attachment[if self.editor_43 { "source" } else { "parent" }] =
                    json!(self.name_ref()?);
                attachment["timelines"] = json!(if packed {
                    flags & 128 != 0
                } else {
                    self.input.flag()?
                });
            }
            1 | 4 | 6 => {
                if kind == 4 {
                    attachment["closed"] = json!(if packed {
                        flags & 16 != 0
                    } else {
                        self.input.flag()?
                    });
                    attachment["constantSpeed"] = json!(if packed {
                        flags & 32 != 0
                    } else {
                        self.input.flag()?
                    });
                }
                if kind == 6 {
                    attachment["end"] = json!(self.index(SLOTS)?);
                    if self.version >= 43 {
                        attachment["convex"] = json!(flags & 32 != 0);
                        attachment["inverse"] = json!(flags & 64 != 0);
                    }
                }
                let n = self.input.count()?;
                let weighted = if packed {
                    flags & (if kind == 4 { 64 } else { 16 }) != 0
                } else {
                    self.input.flag()?
                };
                attachment["vertexCount"] = json!(n);
                attachment["vertices"] = self.vertices(n, weighted)?;
                if kind == 4 {
                    attachment["lengths"] = json!(self.input.floats(n / 3)?);
                }
            }
            5 => self
                .input
                .fields(&mut attachment, &["rotation", "x", "y"])?,
            _ => unreachable!(),
        }
        if self.editor_43 && kind == 2 {
            // The binary stream caches the slots reached by inheriting linked meshes.
            // Native binding derives those links from the source attachment IDs.
            self.indices(SLOTS)?;
        }
        if self.version == 41 && matches!(kind, 0 | 2 | 3) {
            let present = self.input.flag()?;
            self.sequence(&mut attachment, present)?;
        }
        if self.nonessential {
            match kind {
                2 | 3 => {
                    if kind == 2 {
                        let n = self.input.count()?;
                        attachment["edges"] = self.indices_array(n)?;
                    }
                    self.input.fields(&mut attachment, &["width", "height"])?;
                }
                1 | 4 | 5 | 6 => {
                    self.input.take(4)?;
                }
                _ => {}
            }
        }
        Ok(attachment)
    }
}
