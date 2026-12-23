"""Build a new single-chain copy of the reviewed dual-chain fish fixture."""
import argparse
import hashlib
import json
from pathlib import Path
import struct
import zipfile

SOURCE = "11a6fc8b6bffc2c724dec5984efa32c0c78ab3d253666f150acc41f8af1efd04"


def f32(x):
    return struct.unpack("<f", struct.pack("<f", x))[0]


def convert(document):
    scene = document["scene"]
    rig = scene["skeletal"]
    graph = document["function_graph"]
    names = {r["bone"]["name"]: r["bone"] for r in rig["bones"]}
    ids = {b["id"]: b for b in names.values()}
    remap = {}
    for name, old in names.items():
        if not name.startswith("def_") or name == "def_static_root":
            continue
        live = names["sim_" + name[4:]]
        remap[old["id"]] = live["id"]
        if old["parent_id"] == names["def_static_root"]["id"]:
            # Preserve the exact authored f32 origins, even for the two ear controllers.
            x, y = (f32(old["setup"][k]) - f32(live["setup"][k]) for k in ("x", "y"))
            live["motion_space"] = {"neutral": [x, y, 1., 0., 0., 1.]}
        elif names["sim_" + ids[old["parent_id"]]["name"][4:]]["id"] != live["parent_id"]:
            raise ValueError("Conflicting parent on " + name)

    constraints = rig["skeletal_constraints"]
    for record in constraints.copy():
        solver = record["solver"]
        if not solver["name"].startswith("xfer_"):
            continue
        key = solver["binding"]["instance_id"]
        app, = graph["instances"].pop(key)["applications"]
        binding = app["target"]["binding"]
        if remap[binding["bones"][0]] != binding["target"] or any(v != 1 for v in binding["setup"].values()):
            raise ValueError("Partial or mismatched transfer " + key)
        for function in (key, key + "/solver"):
            graph["functions"].pop(function)
        constraints.remove(record)
    rig["bones"] = [r for r in rig["bones"] if not r["bone"]["name"].startswith("def_")]
    bindings = [m["skinning"] for m in scene["meshes"] if m.get("skinning")]
    bindings.extend(t["warp_skinning"]["binding"] for t in scene["transforms"] if t.get("warp_skinning"))
    for skin in bindings:
        for v in skin["vertices"]:
            for influence in v["influences"]:
                bind = influence["bind"]
                bind["bone_id"] = remap[bind["bone_id"]]
    if (len(rig["bones"]), len(constraints), len(bindings), sum("motion_space" in b for b in ids.values())) != (74, 44, 73, 16):
        raise ValueError("Unexpected rig topology")
    payload = json.dumps(document)
    if any(b["id"] in payload for n, b in names.items() if n.startswith("def_")):
        raise ValueError("Unresolved deformation bone dependency")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    with args.source.open("rb") as stream:
        if hashlib.file_digest(stream, "sha256").hexdigest() != SOURCE:
            parser.error("Only the reviewed fixture is supported. Check for extra references, keys or partial transfers.")
        with zipfile.ZipFile(stream) as original:
            project = json.loads(original.read("project.json"))
            convert(project["document"])
            payload = json.dumps(project, ensure_ascii=False, separators=(",", ":")).encode()
            manifest = json.loads(original.read("format.json"))
            manifest["document_sha256"] = hashlib.sha256(payload).hexdigest()
            edits = {"format.json": json.dumps(manifest), "project.json": payload}
            with zipfile.ZipFile(args.output, "x", zipfile.ZIP_DEFLATED) as output:
                for key in original.namelist():
                    output.writestr(key, edits[key] if key in edits else original.read(key))


if __name__ == "__main__":
    main()
