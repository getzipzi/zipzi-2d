use zipzi_core::function::Domain;

pub(super) fn bounds(domain: Domain) -> (f32, f32) {
    match domain {
        Domain::Control(d) | Domain::Degrees(d) => (d.minimum, d.maximum),
        Domain::Weight => (0., 1.),
        Domain::Seconds { duration, .. } => (0., duration),
    }
}
