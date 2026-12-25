use ag_psd::psd::ReadOptions;
use ag_psd::read_psd;
fn u32be(bytes: &[u8], pos: usize) -> u32 {
    u32::from_be_bytes(bytes[pos..pos + 4].try_into().unwrap())
}

#[test]
fn exports_document_with_layers_and_composite() {
    let layer = |name: &str, hidden| {
        let mut layer = ag_psd::psd::Layer::default();
        layer.additional_info.name = Some(name.into());
        layer.hidden = Some(hidden);
        layer.image_data = Some(ag_psd::PixelData {
            width: 64,
            height: 64,
            data: [20, 50, 90, 255].repeat(64 * 64),
        });
        layer
    };
    let source = ag_psd::psd::Psd {
        width: 64.,
        height: 64.,
        color_mode: Some(ag_psd::psd::ColorMode::Rgb),
        bits_per_channel: Some(8.),
        children: Some(vec![layer("face", false), layer("眼", true)]),
        ..Default::default()
    };
    let input = ag_psd::write_psd(&source, &Default::default());
    let draft = zipzi_psd::import_psd_pixels(&input).unwrap();
    let (psd, report) = zipzi_psd::export::from_document(&draft.document, &|asset| {
        let pixels = draft.assets.iter().find(|p| p.id == asset.id).unwrap();
        Ok(zipzi_core::image::DecodedImage {
            width: pixels.width,
            height: pixels.height,
            rgba: pixels.rgba.clone(),
        })
    })
    .unwrap();
    assert_eq!((report.width, report.height, report.layers), (256, 256, 2));
    let bundle = zipzi_psd::import_psd(&psd).unwrap();
    assert_eq!(bundle.report.raster_layers, report.layers);
    assert_eq!(bundle.assets.len(), report.layers);
    assert!(bundle.document.builder().freeze().is_ok());
    assert_eq!(&psd[..4], b"8BPS");
    assert_eq!(u32be(&psd, 14), report.height);
    assert_eq!(u32be(&psd, 18), report.width);
    let layer_section = 26 + 4 + 4;
    let layer_info = layer_section + 4;
    assert!(u32be(&psd, layer_section) > 0);
    let parsed = read_psd(
        &psd,
        &ReadOptions {
            skip_composite_image_data: Some(true),
            use_image_data: Some(true),
            ..Default::default()
        },
    )
    .unwrap();
    let tree = parsed.children.unwrap();
    fn flatten<'a>(
        tree: &'a [ag_psd::psd::Layer],
        groups: &mut usize,
    ) -> Vec<&'a ag_psd::psd::Layer> {
        let mut layers = Vec::new();
        for layer in tree {
            if let Some(children) = &layer.children {
                *groups += 1;
                layers.extend(flatten(children, groups));
            } else {
                layers.push(layer);
            }
        }
        layers
    }
    let mut groups = 0;
    let children = flatten(&tree, &mut groups);
    assert_eq!(children.len(), report.layers);
    // Folder start/end records participate in PSD's signed layer count.
    assert_eq!(
        i16::from_be_bytes(psd[layer_info + 4..layer_info + 6].try_into().unwrap()).unsigned_abs()
            as usize,
        report.layers + 2 * groups
    );
    // Linear filtering adds intermediate colors; compare compression with the
    // decoded payload instead of a size tuned to nearest-neighbor output.
    let raw_bytes: usize = children
        .iter()
        .map(|layer| {
            layer
                .image_data
                .as_ref()
                .map_or(0, |image| image.data.len())
                + layer
                    .additional_info
                    .mask
                    .as_ref()
                    .and_then(|mask| mask.image_data.as_ref())
                    .map_or(0, |image| image.data.len())
        })
        .sum();
    assert!(psd.len() < raw_bytes / 2, "PSD layers should be compressed");
    let hidden: Vec<_> = children
        .iter()
        .filter(|layer| layer.hidden == Some(true))
        .collect();
    assert_eq!(hidden.len(), 1);
    assert!(hidden.iter().all(|layer| layer
        .image_data
        .as_ref()
        .unwrap()
        .data
        .as_chunks::<4>()
        .0
        .iter()
        .any(|pixel| pixel[3] != 0)));
    assert!(psd.windows(4).any(|bytes| bytes == b"luni"));
    let composite = layer_section + 4 + u32be(&psd, layer_section) as usize;
    assert_eq!(&psd[composite..composite + 2], &[0, 1]);
    assert!(psd[composite + 2..].iter().any(|&value| value != 0));
}
