use super::super::properties::{FromProperty, Ordered, Properties};
use super::*;
pub(super) fn feature(name: &str) -> Status {
    Status::error("UNSUPPORTED_SPINE_FEATURE", name)
}
impl Decoder<'_> {
    pub(super) fn track_target(&self, group: usize, index: usize) -> Result<String> {
        if self.editor_43 && group >= IK {
            let (kind, name) = self
                .constraints
                .get(index)
                .ok_or_else(|| self.input.err("invalid constraint index"))?;
            if *kind != group {
                return Err(self.input.err("wrong constraint type"));
            }
            Ok(name.clone())
        } else {
            self.lookup(group, index)
        }
    }
    pub(super) fn constraints43(&mut self, root: &mut Value) -> Result<()> {
        let mut list = Vec::new();
        for _ in 0..self.input.count()? {
            let name = self.input.name()?;
            let kind = match self.input.byte()? {
                0 => IK,
                1 => PATH,
                2 => TRANSFORM,
                3 => PHYSICS,
                4 => SLIDER,
                _ => return Err(self.input.err("unknown constraint type")),
            };
            let mut constraint = json!({"name":name,"type":GROUPS[kind]});
            if kind == SLIDER {
                let flags = self.input.byte()?;
                constraint["skin"] = json!(flags & 1 != 0);
                constraint["loop"] = json!(flags & 2 != 0);
                constraint["additive"] = json!(flags & 4 != 0);
                if flags & 8 != 0 {
                    let key = if self.nonessential && flags & 64 != 0 {
                        "max"
                    } else {
                        "time"
                    };
                    constraint[key] = json!(self.input.float()?);
                }
                constraint["mix"] = json!(if flags & 16 == 0 {
                    0.
                } else if flags & 32 != 0 {
                    self.input.float()?
                } else {
                    1.
                });
                if flags & 64 != 0 {
                    constraint["bone"] = json!(self.index(BONES)?);
                    constraint["local"] = json!(flags & 128 != 0);
                    constraint["from"] = json!(f64::from(self.input.float()?));
                    let property = u32::from(self.input.byte()?);
                    constraint["property"] = json!(self.input.choice(
                        property,
                        &["rotate", "x", "y", "scaleX", "scaleY", "shearY"]
                    )?);
                    constraint["to"] = json!(f64::from(self.input.float()?));
                    // Preserve the exact decoded float when crossing the
                    // JSON bridge. Rounding a scale can change a loop boundary.
                    constraint["scale"] = json!(f64::from(self.input.float()?));
                }
            } else if kind == PHYSICS {
                constraint["bone"] = json!(self.index(BONES)?);
                self.physics(&mut constraint)?;
                if let Some(x) = constraint["scaleX"].as_f64().filter(|x| *x < 0.) {
                    let (mode, base) = if x < -2. {
                        ("volume", -2.)
                    } else {
                        ("uniform", -1.)
                    };
                    constraint["scaleY"] = json!(mode);
                    constraint["scaleX"] = json!(base - x);
                }
            } else {
                constraint["bones"] = json!(self.indices(BONES)?);
                let key = match kind {
                    IK => "target",
                    PATH => "slot",
                    _ => "source",
                };
                constraint[key] = json!(self.index(if kind == PATH { SLOTS } else { BONES })?);
                let flags = self.input.byte()?;
                constraint["skin"] = json!(flags & 1 != 0);
                match kind {
                    IK => {
                        if flags & 2 != 0 {
                            constraint["scaleY"] =
                                json!(self.input.enumeration(&["none", "uniform", "volume"])?);
                        }
                        constraint["bendPositive"] = json!(flags & 4 == 0);
                        constraint["compress"] = json!(flags & 8 != 0);
                        constraint["stretch"] = json!(flags & 16 != 0);
                        constraint["mix"] = json!(if flags & 32 == 0 {
                            0.
                        } else if flags & 64 == 0 {
                            1.
                        } else {
                            self.input.float()?
                        });
                        if flags & 128 != 0 {
                            constraint["softness"] = json!(self.input.float()?);
                        }
                    }
                    PATH => {
                        constraint["positionMode"] = json!(self
                            .input
                            .choice(u32::from((flags >> 1) & 1), &["fixed", "percent"])?);
                        constraint["spacingMode"] = json!(self.input.choice(
                            u32::from((flags >> 2) & 3),
                            &["length", "fixed", "percent", "proportional"]
                        )?);
                        constraint["rotateMode"] = json!(self.input.choice(
                            u32::from((flags >> 4) & 3),
                            &["tangent", "chain", "chainScale"]
                        )?);
                        if flags & 128 != 0 {
                            constraint["rotation"] = json!(self.input.float()?);
                        }
                        self.input.fields(
                            &mut constraint,
                            &["position", "spacing", "mixRotate", "mixX", "mixY"],
                        )?;
                    }
                    TRANSFORM => {
                        for (i, k) in ["localSource", "localTarget", "additive", "clamp"]
                            .iter()
                            .enumerate()
                        {
                            constraint[*k] = json!(flags & (2 << i) != 0);
                        }
                        let props = self.properties(flags >> 5)?;
                        self.ordered_properties.insert(name.clone(), props);
                        for fields in [
                            &["rotation", "x", "y", "scaleX", "scaleY", "shearY"],
                            &setup::TRANSFORM_MIX,
                        ] {
                            let flags = self.input.byte()?;
                            for (i, k) in fields.iter().enumerate() {
                                constraint[*k] = json!(if flags & (1 << i) != 0 {
                                    self.input.float()?
                                } else {
                                    0.
                                });
                            }
                        }
                    }
                    _ => unreachable!(),
                }
            }
            self.constraints.push((kind, name));
            list.push(constraint);
        }
        root["constraints"] = Value::Array(list);
        Ok(())
    }
    fn properties(&mut self, n: u8) -> Result<Properties> {
        let fields = ["rotate", "x", "y", "scaleX", "scaleY", "shearY"];
        let mut props = Ordered(Vec::new());
        for _ in 0..n {
            let from = self.input.enumeration(&fields)?.to_owned();
            let offset = self.input.float()?;
            let mut to = Ordered(Vec::new());
            for _ in 0..self.input.byte()? {
                let dest = self.input.enumeration(&fields)?;
                let mut p = json!({});
                self.input.fields(&mut p, &["offset", "max", "scale"])?;
                to.0.push((dest.into(), p));
            }
            props.0.push((from, FromProperty { offset, to }));
        }
        Ok(props)
    }
}
