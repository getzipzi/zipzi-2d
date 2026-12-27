"""Build a new single-chain copy of the reviewed dual-chain fish fixture."""
import argparse
from copy import deepcopy
import hashlib
import json
from itertools import product
from pathlib import Path
import struct
import uuid
import zipfile

# Only the reconstructed current-format dual chain. See the Bone verification
# record for the privately held single-chain source and comparison procedure.
SOURCE = "5e00f799ea41d4ffc361079c12b48611b440f32fc0ca37588fc7a9a18b58fe6b"

# Mean root displacement in the evaluated parent Warps, in model units.
# Rows are ParamAngleY = -30, 0, 30. Columns are ParamAngleX = -30, 0, 30.
# Use separate branches: a turn moves the back of the head against the bangs.
HEAD_XY = {
    "front": (
        ((-167.2, -119.3), (0, -108.7), (158.9, -118.3)),
        ((-121.9, -0.5), (0, 0), (125.8, -0.5)),
        ((44.6, 11.3), (0, 40.2), (-40.9, 11.2)),
    ),
    "back": (
        ((34.6, -42.7), (0, -41.7), (-34.8, -42.7)),
        ((101.4, 0), (0, 0), (-101.6, 0)),
        ((194.7, -151.4), (0, -143.3), (-194.9, -151.4)),
    ),
    "ears": (
        ((-58.2, -92.5), (0, -31.5), (58.2, -92.5)),
        ((-36.7, 0), (0, 0), (36.7, 0)),
        ((81.7, -58.2), (0, -43.9), (-81.7, -58.2)),
    ),
}


def f32(x):
    """Match the precision of the reviewed simulation inputs and key values."""
    return struct.unpack("<f", struct.pack("<f", x))[0]


def bone_parent(bone_id):
    return {"kind": "bone", "value": bone_id}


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
        if old["parent_id"] == bone_parent(names["def_static_root"]["id"]):
            # Preserve the exact authored f32 origins, even for the two ear controllers.
            x, y = (f32(old["setup"][k]) - f32(live["setup"][k]) for k in ("x", "y"))
            live["motion_space"] = {"neutral": [x, y, 1., 0., 0., 1.]}
        else:
            source_parent = ids[old["parent_id"]["value"]]["name"]
            if live["parent_id"] != bone_parent(names["sim_" + source_parent[4:]]["id"]):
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
    pivots = [r for r in rig["bones"] if r["bone"]["inherit"] == "Direction"]
    if len(pivots) != 99 or any(r["bone"]["length"] != 0 for r in pivots):
        raise ValueError("Unexpected direction pivots")
    native_count = len(rig["bones"]) - len(pivots)
    roots = sum("motion_space" in b for b in ids.values())
    if (native_count, len(constraints), len(bindings), roots) != (74, 44, 73, 16):
        raise ValueError("Unexpected rig topology")
    payload = json.dumps(document)
    if any(b["id"] in payload for n, b in names.items() if n.startswith("def_")):
        raise ValueError("Unresolved deformation bone dependency")


def share_physics_outputs(document):
    """Let ordinary bone tables read the same physics nodes as the three body BlendShapes."""
    graph = document["function_graph"]
    character = graph["instances"]["character"]
    inputs = graph["functions"]["character"]["inputs"]
    physics = document["physics"]
    instance = graph["instances"][physics["binding"]["instance_id"]]
    outputs = graph["functions"][instance["function_id"]]["outputs"]
    for name in ("ParamBodyAngleRX", "ParamBodyAngleX2", "HipAngleX2"):
        # A BlendShape is not a legal bone table input. Add a normal output
        # destination on the same solver node without advancing a second rig.
        source, = (k for k, d in character["drivers"].items() if d["runtime_id"] == name)
        control, = (c for c in inputs if c["id"] == source)
        original, = (a for a in instance["applications"]
                     if a["target"]["mapping"]["destination"].get("parameter_id") == source)
        output, = (o for o in outputs if o["id"] == original["output_id"])
        key = str(uuid.uuid5(uuid.UUID(source), "bone-control"))
        port = str(uuid.uuid5(uuid.UUID(original["id"]), "bone-output"))
        inputs.append(dict(control, id=key, name="骨骼 · " + control["name"]))
        character["drivers"][key] = dict(kind="control", runtime_id="Bone" + name, classification="normal")
        # Native physics serializes both lists in rig order.
        outputs.insert(outputs.index(output) + 1, dict(output, id=port))
        extra = deepcopy(original)
        extra["id"] = extra["output_id"] = port
        mapping = extra["target"]["mapping"]
        mapping["id"] = port
        mapping["destination"]["parameter_id"] = key
        apps = instance["applications"]
        apps.insert(apps.index(original) + 1, extra)
        physics["meta"]["TotalOutputCount"] += 1


def correct_drivers(document):
    """Recalibrate the physical parents without changing the 16 neutral skin frames."""
    share_physics_outputs(document)
    rig = document["scene"]["skeletal"]
    bones = {r["bone"]["name"]: r["bone"] for r in rig["bones"]}
    graph = document["function_graph"]
    functions = graph["functions"]
    character = graph["instances"]["character"]
    drivers = {v["runtime_id"]: k for k, v in character["drivers"].items()}
    calls = {c["id"]: c for c in functions["character"]["calls"]}
    bindings = {
        t["target"]["value"]: calls[a["id"]]
        for a in character["applications"]
        if (t := a["target"])["kind"] == "shape_domain" and t["target"]["kind"] == "bone"
    }

    def grid(name, label, parameters, offsets, *, keep_second=False):
        bone = bones[name]
        bone["name"] = label
        call = bindings[bone["id"]]
        table = functions[call["function_id"]]
        axes = table["axes"]
        call["arguments"] = {a["id"]: drivers[p] for a, p in zip(axes, parameters, strict=True)}
        columns = {port: table["outputs"][port]["values"] for port in ("x", "y", "rotation")}
        # Column storage varies the first axis fastest. Preserve breath / lean
        # by copying the neutral first-axis value for every second-axis key.
        values = [[s["value"] for s in axis["samples"]] for axis in axes]
        neutral = values[0].index(0)
        stride = len(values[0])
        base = {key: column[neutral::stride] for key, column in columns.items()}
        for slot, point in enumerate(product(*reversed(values))):
            inputs = point[-1:] if keep_second else reversed(point)
            dx, dy, angle = offsets(*(v / 30 for v in inputs))
            for key, delta in (("x", dx), ("y", dy), ("rotation", angle)):
                origin = base[key][slot // stride] if keep_second else bone["setup"][key]
                columns[key][slot] = f32(origin + delta)
        return bone

    # The raw tracking inputs already feed these channels via parameter physics.
    # Each offset is relative to the physical driver's existing rotation pivot.
    head = grid("sim_head_drv_body_yz", "sim_head_drv_body_yz",
                ("ParamBodyAngleY", "ParamBodyAngleZ"),
                lambda y, z: (285.5 * z, {-1: -394.3, 0: 0, 1: 57.4}[y] - 130 * abs(z), 0.663 * z))
    breath = grid("sim_head_drv_pos_z_breath", "sim_head_drv_rx_breath",
                  ("BoneParamBodyAngleRX", "ParamBreath"),
                  lambda x: (217.4 * x, -4.6 * abs(x), -2.422 * x), keep_second=True)
    breath["parent_id"] = bone_parent(head["id"])
    lean = grid("sim_head_drv_pangle_z_lean", "sim_head_drv_x2_lean",
                ("BoneParamBodyAngleX2", "LeanInput"),
                lambda x: (60.8 * x, -24.1 * abs(x), 1.654 * x), keep_second=True)
    roll = grid("sim_head_drv_raw_angle_z", "sim_head_drv_pangle_z", ("ParamAngleZ",),
                lambda z: (24.7 * z, 0, -17.8 * z))
    roll["parent_id"] = bone_parent(lean["id"])
    roots = [b for b in bones.values() if b["parent_id"] == bone_parent(roll["id"])]
    branches = {}
    for old, group in [("pangle_xy", "front"), ("raw_angle_xyz", "back"), ("pos_xy", "ears")]:
        samples = HEAD_XY[group]
        branch = grid("sim_head_drv_" + old, f"sim_head_drv_{group}_xy",
                      ("ParamAngleX", "ParamAngleY"),
                      lambda x, y: (*samples[int(y) + 1][int(x) + 1], 0))
        branch["parent_id"] = bone_parent(roll["id"])
        branches[group] = branch["id"]
    for root in roots:
        name = root["name"]
        group = "ears" if name.startswith("sim_ear_") else "back" if name.startswith("sim_bh_") else "front"
        root["parent_id"] = bone_parent(branches[group])

    # Keep the tail's separate AngleX response. None of its parents read ParamAngleX.
    grid("sim_tail_drv_body_xy", "sim_tail_drv_body_xy", ("ParamBodyAngleX", "ParamBodyAngleY"),
         lambda x, y: ({-1: 201.2, 0: 0, 1: -174.3}[x], {-1: 214.8, 0: 0, 1: 53.9}[y], 0))
    grid("sim_tail_drv_body_z_breath", "sim_tail_drv_body_z_breath",
         ("ParamBodyAngleZ", "ParamBreath"),
         lambda z: (0, -50.9 * abs(z) + 1.4 * z, -7 * z), keep_second=True)
    grid("sim_tail_drv_pos_xy", "sim_tail_drv_rx_x2", ("BoneParamBodyAngleRX", "BoneParamBodyAngleX2"),
         lambda r, x: (150.7 * r + 134.6 * x, -3.2 * abs(r) - 6.9 * abs(x), -2.422 * r + 2.45 * x))
    grid("sim_tail_drv_pos_z_lean", "sim_tail_drv_hip_lean", ("BoneHipAngleX2", "LeanInput"),
         lambda x: ({-1: -107.3, 0: 0, 1: 93.9}[x], 0, 0), keep_second=True)


def write_copy(original, project, path):
    payload = json.dumps(project, ensure_ascii=False, separators=(",", ":")).encode()
    manifest = json.loads(original.read("format.json"))
    manifest["document_sha256"] = hashlib.sha256(payload).hexdigest()
    edits = {"format.json": json.dumps(manifest), "project.json": payload}
    with zipfile.ZipFile(path, "x", zipfile.ZIP_DEFLATED) as output:
        for key in original.namelist():
            output.writestr(key, edits[key] if key in edits else original.read(key))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--correct-drivers", action="store_true",
                        help="Remove duplicate tracking inputs and fit physical roots to the fish Warps")
    parser.add_argument("--dual-reference", type=Path,
                        help="Also save the corrected dual chain for vertex comparison")
    args = parser.parse_args()
    if args.dual_reference and not args.correct_drivers:
        parser.error("--dual-reference requires --correct-drivers")
    with args.source.open("rb") as stream:
        if hashlib.file_digest(stream, "sha256").hexdigest() != SOURCE:
            parser.error("Only the reviewed fixture is supported. Check for extra references, keys or partial transfers.")
        with zipfile.ZipFile(stream) as original:
            project = json.loads(original.read("project.json"))
            if args.correct_drivers:
                correct_drivers(project["document"])
                if args.dual_reference:
                    write_copy(original, project, args.dual_reference)
            convert(project["document"])
            write_copy(original, project, args.output)


if __name__ == "__main__":
    main()
