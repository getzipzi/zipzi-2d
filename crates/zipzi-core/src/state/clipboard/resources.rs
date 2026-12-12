use super::*;

impl ObjectClipboard {
    pub(super) fn copy_resources(
        &self,
        builder: &mut DocumentBuilder,
        map: &BTreeMap<String, String>,
        previous: &BTreeMap<String, String>,
        names: &mut Names<'_>,
    ) -> Result<(), Status> {
        let assets: Vec<_> = self
            .source
            .asset_order()
            .iter()
            .filter(|id| map.contains_key(*id))
            .cloned()
            .collect();
        if !assets.is_empty() {
            let mut order = builder.asset_order().to_vec();
            for id in &assets {
                let mut asset = self.source.asset(id).unwrap().clone();
                asset.id.clone_from(&map[id]);
                names.assign("textures", &mut asset.name);
                builder.create_asset(asset)?;
            }
            insert_batch(&mut order, &assets, map, previous, false);
            builder.reorder(RecordDomain::Asset, order)?;
        }
        let attachments: Vec<_> = self
            .source
            .package_attachments()
            .iter()
            .filter(|a| map.contains_key(&a.id))
            .collect();
        if !attachments.is_empty() {
            let mut records = builder.package_attachments().clone();
            let mut used: HashSet<_> = records.iter().map(|a| a.path.to_lowercase()).collect();
            used.extend(
                builder
                    .missing_attachments()
                    .iter()
                    .map(|p| p.to_lowercase()),
            );
            let mut copies = vec![];
            for a in attachments {
                let (stem, ext) = match a.path.rsplit_once('.') {
                    Some((stem, ext)) if !ext.contains('/') => (stem, format!(".{ext}")),
                    _ => (a.path.as_str(), String::new()),
                };
                let path = (1..)
                    .map(|i| {
                        if i == 1 {
                            format!("{stem}_copy{ext}")
                        } else {
                            format!("{stem}_copy{i}{ext}")
                        }
                    })
                    .find(|name| used.insert(name.to_lowercase()))
                    .unwrap();
                copies.push((
                    &a.id,
                    PackageAttachment {
                        id: map[&a.id].clone(),
                        path,
                        bytes: a.bytes.clone(),
                    },
                ));
            }
            placement::insert_records(&mut records, copies, previous, false, |a| Some(&a.id));
            builder.set_package_attachments(records)?;
        }
        Ok(())
    }
}
