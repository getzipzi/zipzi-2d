//! Exercises an exported asset with the game's default dependency graph.
//! This fixture was baked from fixtures/spine_compat/reach-4.2.json.
use zipzi_rust::RigClip;

const ASSET: &[u8] = include_bytes!("data/reach.zzr");

#[test]
fn standalone_players_share_a_clip_but_keep_separate_clocks() {
    fn shareable<T: Send + Sync>() {}
    shareable::<RigClip>();
    shareable::<zipzi_rust::RigPlayer>();
    let clip = RigClip::from_bytes(ASSET).unwrap();
    assert_eq!(clip.bones().len(), 2);
    assert_eq!(clip.texture_ids().len(), 1);
    assert_eq!(clip.events_between(None, 0.5)[0].value, "tap");
    assert!(clip.events_between(Some(0.5), 1.).is_empty());
    let mut first = clip.player();
    let mut second = clip.player();
    drop(clip);
    let pose = first.sample_playback(0.5).unwrap();
    let other = second.sample(0.).unwrap();
    assert_ne!(pose.positions(), other.positions());
    let tile = pose.draws().next().unwrap();
    assert_eq!(
        (tile.texture, tile.uvs.len(), tile.indices.len()),
        (0, 4, 6)
    );
    assert_eq!(first.time(), 0.5);
    assert_eq!(second.time(), 0.);
    for bad in [-1., f64::INFINITY, f64::NAN] {
        assert!(first.sample_playback(bad).is_err());
        assert_eq!(first.time(), 0.5);
    }
}

#[test]
fn incompatible_or_truncated_clips_are_rejected() {
    for end in 0..ASSET.len() {
        assert!(RigClip::from_bytes(&ASSET[..end]).is_err());
    }
    for i in [0, 6, 8, 23] {
        let mut corrupt = ASSET.to_vec();
        corrupt[i] ^= 1;
        assert!(RigClip::from_bytes(&corrupt).is_err());
    }
    let mut corrupt = ASSET.to_vec();
    corrupt.push(0);
    assert!(RigClip::from_bytes(&corrupt).is_err());
}
