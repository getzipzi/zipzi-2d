//! Print a portable pose sample from a package without loading authoring code.
use serde_json::json;
use std::{error::Error, path::Path};
use zipzi_rust::{Activation, GameModel, Lookup, ObjectKind};

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let root = args
        .next()
        .ok_or("pose PACKAGE [MOTION_NAME [SECONDS ...]]")?;
    let (game, _) = GameModel::load(Path::new(&root))?;
    let m = game.model;
    let mut clock = m.timeline();
    let motion = args.next();
    if let Some(name) = &motion {
        clock.schedule(0., Activation::immediate(m.motion_by_name(name)?))?;
    }
    let times = args
        .map(|v| v.parse::<f64>())
        .collect::<Result<Vec<_>, _>>()?;
    for time in std::iter::once(0.).chain(times) {
        clock.advance_to(time)?;
        let pose = clock.pose().unwrap();
        let hits=pose.hits().iter().map(|h|{
            let mesh=h.mesh.map(|i|&m.meshes().nth(i).unwrap().runtime_id);
            json!({"id":h.id,"name":h.name,"mesh":mesh,"min":h.bounds.min,"max":h.bounds.max,"vertices":h.points.len()})
        }).collect::<Vec<_>>();
        let sockets = pose
            .sockets()
            .iter()
            .map(|p| json!({"id":p.id,"position":p.position,"rotation":p.rotation}))
            .collect::<Vec<_>>();
        let params = pose
            .parameters()
            .collect::<std::collections::BTreeMap<_, _>>();
        let events = clock
            .events()
            .map(|e| json!({"activation":e.activation,"lane":e.lane,"cycle":e.cycle,"key":e.event}))
            .collect::<Vec<_>>();
        println!(
            "{}",
            json!({"motion":motion,"time":time,"parameters":params,"events":events,"hits":hits,"sockets":sockets,
            "eye":m.bind(ObjectKind::Parameter,Lookup::RuntimeId("ParamEyeLOpen")).ok().map(|id|m.bound_id(id).unwrap())})
        );
    }
    Ok(())
}
