use zipzi_contract::{
    authoring::ObjectKind,
    kernel_commands::{Command, ObjectAddress},
    kernel_wire::Query,
};
use zipzi_core::Vec2;
use zipzi_runtime::{ClientId, QuerySource, Runtime, SessionKey};
use zipzi_sdk::{MeshCreateSpec, MeshGeometry};

fn id(n: usize) -> String {
    format!("79800000-0000-4000-8000-{n:012x}")
}
fn spec(n: usize, name: &str) -> MeshCreateSpec {
    MeshCreateSpec {
        id: Some(id(n)),
        name: name.into(),
        texture_asset_id: String::new(),
        geometry: MeshGeometry {
            vertex_ids: vec![42, 7, 99],
            positions: vec![Vec2::new(0., 0.), Vec2::new(1., 0.), Vec2::new(0., 1.)],
            uvs: vec![Vec2::new(0., 0.); 3],
            triangles: vec![[42, 7, 99]],
            meshing: None,
        },
    }
}
fn populated(rt: &mut Runtime, client: ClientId) -> SessionKey {
    let session = rt
        .create_session(client, &id(1), Default::default())
        .unwrap();
    let QuerySource::Published(version) = rt.read_snapshot(client, session).unwrap().source else {
        panic!("expected published source")
    };
    let draft = rt.begin_draft(client, version).unwrap();
    let (draft, _) = rt
        .commands(
            client,
            draft,
            [(2, "Other"), (3, "Other"), (4, "Wanted")]
                .into_iter()
                .map(|(n, name)| Command::CreateMesh {
                    spec: spec(n, name),
                })
                .collect(),
        )
        .unwrap();
    rt.publish(client, draft, "Fixture").unwrap();
    session
}

fn page(offset: usize, limit: usize) -> Query {
    Query::Collection {
        kind: ObjectKind::Mesh,
        offset,
        limit,
    }
}

#[test]
fn mesh_pages_keep_order_and_one_frozen_publication_source() {
    let mut rt = Runtime::default();
    let client = rt.register_client().unwrap();
    let session = populated(&mut rt, client);
    let source = rt.read_snapshot(client, session).unwrap().source;
    let first = rt.query(client, source, page(0, 2)).unwrap();
    assert_eq!(first["value"]["records"][0]["address"]["id"], id(2));
    assert_eq!(first["value"]["records"][1]["address"]["id"], id(3));
    let offset = first["value"]["next_offset"].as_u64().unwrap() as usize;
    assert_eq!(offset, 2);
    let second = rt.query(client, source, page(offset, 2)).unwrap();
    assert_eq!(second["source"], first["source"]);
    assert_eq!(second["content"], first["content"]);
    assert_eq!(second["value"]["records"][0]["address"]["id"], id(4));
    assert_eq!(
        second["value"]["records"][0]["value"]["vertex_ids"],
        serde_json::json!([42, 7, 99])
    );
    assert!(second["value"]["next_offset"].is_null());
    for limit in [0, 257] {
        assert_eq!(
            rt.query(client, source, page(0, limit)).unwrap_err().code,
            "RESOURCE_LIMIT"
        );
    }
}

#[test]
fn mesh_summaries_fit_a_bound_that_rejects_full_records() {
    let open = |result_bytes| {
        let mut rt = Runtime::new(zipzi_runtime::RuntimeLimits {
            result_bytes,
            ..Default::default()
        });
        let client = rt.register_client().unwrap();
        let session = populated(&mut rt, client);
        let source = rt.read_snapshot(client, session).unwrap().source;
        (rt, client, source)
    };
    let summaries = |limit| Query::MeshSummaries { offset: 0, limit };
    // The old two-record budget still fits a single summary. Sequence
    // metadata and typed texture references also count against the page.
    let (small, reader, snapshot) = open(360);
    for query in [page(0, 2), summaries(2)] {
        assert_eq!(
            small.query(reader, snapshot, query).unwrap_err().code,
            "RESOURCE_LIMIT"
        );
    }
    let first = small.query(reader, snapshot, summaries(1)).unwrap();
    let value = &first["value"]["records"][0]["value"];
    assert_eq!(value["sequence_frame_count"], 0);
    assert_eq!(value.get("timeline_source"), Some(&serde_json::Value::Null));
    assert_eq!(value["texture_asset_id"]["kind"], "unspecified");

    // The first two records have identical encoded lengths. Fit both
    // exactly, then reject the same page with one byte less.
    let pair_bytes = 2 * serde_json::to_vec(value).unwrap().len();
    let (tight, reader, snapshot) = open(pair_bytes - 1);
    assert_eq!(
        tight
            .query(reader, snapshot, summaries(2))
            .unwrap_err()
            .code,
        "RESOURCE_LIMIT"
    );
    let (rt, client, source) = open(pair_bytes);
    assert_eq!(
        rt.query(client, source, page(0, 2)).unwrap_err().code,
        "RESOURCE_LIMIT"
    );
    let first = rt.query(client, source, summaries(2)).unwrap();
    assert_eq!(first["value"]["next_offset"], 2);
    let record = &first["value"]["records"][0];
    assert_eq!(record["address"]["id"], id(2));
    assert_eq!(record["value"]["name"], "Other");
    assert_eq!(
        record["value"]["base_bounds"],
        serde_json::json!([0.0, 0.0, 1.0, 1.0])
    );
    assert!(record["value"].get("vertex_ids").is_none());
    let last = rt
        .query(
            client,
            source,
            Query::MeshSummaries {
                offset: 2,
                limit: 2,
            },
        )
        .unwrap();
    assert_eq!(last["source"], first["source"]);
    assert_eq!(last["content"], first["content"]);
    assert_eq!(last["value"]["records"][0]["address"]["id"], id(4));
    assert!(last["value"]["next_offset"].is_null());
}

#[test]
fn stale_draft_page_queries_do_not_abort_the_current_candidate() {
    let mut rt = Runtime::default();
    let client = rt.register_client().unwrap();
    let session = populated(&mut rt, client);
    let QuerySource::Published(version) = rt.read_snapshot(client, session).unwrap().source else {
        panic!("expected published source")
    };
    let initial = rt.begin_draft(client, version).unwrap();
    let first = rt
        .query(client, QuerySource::Draft(initial), page(0, 1))
        .unwrap();
    let rename = |n, name: &str| Command::Rename {
        target: ObjectAddress {
            kind: ObjectKind::Mesh,
            id: id(n),
        },
        name: name.into(),
    };
    let (draft, _) = rt
        .commands(client, initial, vec![rename(2, "Changed")])
        .unwrap();
    assert_eq!(
        rt.query(client, QuerySource::Draft(initial), page(1, 1))
            .unwrap_err()
            .code,
        "STALE_SOURCE"
    );
    let (draft, _) = rt
        .commands(client, draft, vec![rename(3, "Still editable")])
        .unwrap();
    let current = rt
        .query(client, QuerySource::Draft(draft), page(0, 1))
        .unwrap();
    assert_eq!(current["value"]["records"][0]["value"]["name"], "Changed");
    assert_ne!(current["source"], first["source"]);
    rt.publish(client, draft, "Rename").unwrap();
}

#[test]
fn ordered_pages_and_direct_addresses_agree_at_the_end_of_a_large_snapshot() {
    use zipzi_core::state::{DocumentState, OwnedDocument};
    let document = DocumentState::from_owned(OwnedDocument {
        id: id(1),
        meshes: (2..10_002)
            .map(|n| zipzi_core::Mesh {
                id: id(n),
                runtime_id: id(n),
                name: format!("Mesh {n}"),
                ..Default::default()
            })
            .collect(),
        parameters: vec![zipzi_core::Parameter {
            id: id(10_002),
            runtime_id: "Driver".into(),
            name: "Driver".into(),
            ..Default::default()
        }],
        ..Default::default()
    })
    .unwrap();
    let mut rt = Runtime::default();
    let client = rt.register_client().unwrap();
    let session = rt
        .insert_session(
            client,
            zipzi_sdk::Snapshot::new(document, Default::default()).unwrap(),
        )
        .unwrap();
    let source = rt.read_snapshot(client, session).unwrap().source;
    let page = rt.query(client, source, page(9744, 256)).unwrap();
    let addresses: Vec<_> = (9746..10_002)
        .map(|n| ObjectAddress {
            kind: ObjectKind::Mesh,
            id: id(n),
        })
        .collect();
    let objects = rt
        .query(
            client,
            source,
            Query::Objects {
                addresses: addresses.clone(),
            },
        )
        .unwrap();
    assert_eq!(objects["value"]["records"], page["value"]["records"]);
    assert_eq!(objects["source"], page["source"]);
    assert_eq!(objects["content"], page["content"]);
    let parameter = ObjectAddress {
        kind: ObjectKind::Parameter,
        id: id(10_002),
    };
    let selected = rt
        .query(
            client,
            source,
            Query::Objects {
                addresses: vec![
                    addresses[255].clone(),
                    parameter.clone(),
                    addresses[255].clone(),
                ],
            },
        )
        .unwrap();
    let records = selected["value"]["records"].as_array().unwrap();
    assert_eq!(records[0], records[2]);
    assert_eq!(records[1]["value"]["runtime_id"], "Driver");
    assert_eq!(
        rt.query(
            client,
            source,
            Query::Objects {
                addresses: vec![ObjectAddress {
                    kind: ObjectKind::Mesh,
                    ..parameter
                }],
            }
        )
        .unwrap_err()
        .code,
        "MISSING_OBJECT"
    );
}

#[test]
fn close_protects_other_members_and_reclaims_default_session_slots() {
    let mut rt = Runtime::default();
    let owner = rt.register_client().unwrap();
    let peer = rt.register_client().unwrap();
    for n in 100..140 {
        let session = rt
            .create_session(owner, &id(n), Default::default())
            .unwrap();
        assert_eq!(
            rt.close_session(owner, session, false).unwrap_err().code,
            "UNSAVED_CHANGES"
        );
        rt.close_session(owner, session, true).unwrap();
    }
    assert!(rt.list_sessions(owner).unwrap().is_empty());
    let session = populated(&mut rt, owner);
    rt.attach(peer, session).unwrap();
    let before = rt.read_snapshot(owner, session).unwrap().source;
    assert_eq!(
        rt.close_session(owner, session, true).unwrap_err().code,
        "SESSION_IN_USE"
    );
    assert_eq!(rt.read_snapshot(owner, session).unwrap().source, before);
    rt.detach(peer, session).unwrap();
    rt.close_session(owner, session, true).unwrap();
    assert!(rt.list_sessions(owner).unwrap().is_empty());
}
