"""Installed client behavior shared by Local and Connected."""

from pathlib import Path
from unittest.mock import patch
from uuid import uuid4
import zipzi
from zipzi import values as v

SMILE = Path(__file__).resolve().parents[3] / "fixtures/function_v4/smile-v53.zipzi"


def scene(session):
    part, head, neck, eyes = (str(uuid4()) for _ in range(4))
    rest = v.BoneLocal(x=0, y=0, rotation=0, scale_x=1, scale_y=1, shear_x=0, shear_y=0)
    with session.draft("Actor") as d:
        d.apply(
            v.CommandCreatePart(
                value=v.Part(
                    id=part,
                    name="Actor",
                    runtime_id=part,
                    parent_id="",
                    enabled=True,
                    draw_order=0,
                )
            ),
            *(
                v.CommandCreateBone(
                    part_id=v.PartId(value=part),
                    bone=v.Bone(
                        id=i,
                        name=name,
                        parent_id=parent,
                        length=1,
                        inherit=v.Inherit.NORMAL,
                        setup=rest,
                    ),
                )
                for i, name, parent in [(neck, "Neck", None), (head, "Head", neck)]
            ),
            *(
                v.CommandRig(
                    edit=v.RigEditCreateSlot(
                        id=i, bone=head, name=name, placeholder=str(uuid4())
                    )
                )
                for i, name in [(eyes, "Eyes"), (str(uuid4()), "Mouth")]
            ),
            *(
                v.CommandRig(
                    edit=v.RigEditCreatePlaceholder(
                        id=str(uuid4()), slot=eyes, name=name
                    )
                )
                for name in ("half", "low", "shut")
            ),
            *(
                v.CommandRig(edit=v.RigEditCreateSkin(id=str(uuid4()), name=name))
                for name in ("Day", "Night")
            ),
        )
    return session.model


def listen(session):
    from zipzi import animation as a, values as v

    model = session.model
    head, neck = model.bones["Head"], model.bones["Neck"]
    eyes = model.slots["Eyes"]
    p = eyes.placeholders

    edit = model.edit()
    controls = edit.create_parameters(
        v.ParameterCreateSpec(
            runtime_id="Turn", name="偏头", minimum=-1, maximum=1, default_value=0
        ),
        v.ParameterCreateSpec(
            runtime_id="ResponseAmount",
            name="回应幅度",
            minimum=0,
            maximum=1,
            default_value=0,
        ),
    )
    fn = edit.define(
        "ListenResponse",
        inputs={
            "turn": a.axis(-1, 1),
            "amount": a.axis(0, 1),
        },
    )
    angle = fn.curve("turn", {-1: -6.95, 0: 0, 1: 6.95}, unit=v.Unit.DEGREES)
    weight = fn.curve("amount", {0: 0, 1: 1}, unit=v.Unit.WEIGHT)
    fn.export({"head": angle, "neck": angle * (1.45 / 6.95), "strength": weight})

    call = edit.call(
        fn,
        at="listen",
        inputs={
            "turn": controls["Turn"],
            "amount": controls["ResponseAmount"],
        },
    )
    edit.rotate(head, call["head"], weight=call["strength"])
    edit.rotate(neck, call["neck"], weight=call["strength"])

    shot = edit.motion("听见了", fps=30, end_frame=90)
    strength = shot.parameter(controls["ResponseAmount"], {0: 0.8})
    turn = shot.parameter(
        controls["Turn"],
        {
            0: 0,
            7: 0,
            12: -0.105,
            28: 1,
            37: 0.879,
            47: 0.923,
            55: 0.805,
            72: -0.046,
            82: 0,
            90: 0,
        },
    )
    blink = shot.attachment(
        eyes,
        {
            0: p["Eyes"],
            28: p["half"],
            29: p["low"],
            30: p["shut"],
            32: p["low"],
            33: p["half"],
            35: p["Eyes"],
        },
    )

    return edit, fn, shot, strength, turn, blink


class AnimationCases:
    def test_animation_inventory(self):
        with self.factory() as runtime:
            s = runtime.sessions.create()
            empty = s.model
            self.assertFalse(empty.parameters)
            model = scene(s)
            self.assertEqual([b.name for b in model.bones.tree()], ["Neck", "Head"])
            self.assertEqual(model.bones["Head"].parent, model.bones["Neck"])
            self.assertEqual(len(model.slots["Eyes"].options().mappings), 2)
            self.assertFalse(model.slots["Mouth"].placeholders.match("sh*"))
            with self.assertRaisesRegex(zipzi.SdkFailure, "STALE_SOURCE"):
                empty.describe()
            with s.open(SMILE) as job:
                job.wait()
            model = s.model
            with patch.object(s, "query", wraps=s.query) as query:
                self.assertEqual(len(set(m.id for m in model.meshes)), 34)
                self.assertEqual(query.call_count, 2)
                self.assertTrue(
                    all(
                        isinstance(c.args[0], v.QueryMeshSummaries)
                        for c in query.call_args_list
                    )
                )
            idle = model.motions["Idle"]
            self.assertEqual(idle.track_count, 0)
            self.assertEqual(
                idle.calls.by_path(("blink",)).definition, model.functions["Blink"].id
            )
            self.assertEqual(len(model.functions["Blink"].locations()), 3)
            self.assertEqual(len(model.motions["Blink"].presets), 2)
            with patch.object(
                s,
                "query",
                side_effect=zipzi.SdkFailure(
                    "RESOURCE_LIMIT", "Response exceeds its result bound"
                ),
            ) as query:
                with self.assertRaisesRegex(zipzi.SdkFailure, "offset 0"):
                    model.meshes
                self.assertEqual(
                    [c.args[0].limit for c in query.call_args_list],
                    [32, 16, 8, 4, 2, 1],
                )

    def test_animation_batch(self):
        with self.factory() as runtime:
            s = runtime.sessions.create()
            m = scene(s)
            edit, fn, shot, strength, turn, blink = listen(s)
            with self.assertRaises(ValueError):
                shot.attachment(m.slots["Eyes"], {0: None})
            with self.assertRaises(ValueError):
                shot.bone(m.bones["Head"], v.BoneChannel.ROTATION, {0: 1, 91: 2})
            with self.assertRaises(ValueError):
                edit.call(fn, at="listen", inputs={})
            with self.assertRaises(ValueError):
                fn.input("turn")
            with self.assertRaises(ValueError):
                edit.rotate(scene(runtime.sessions.create()).bones["Head"], None)
            with s.draft("listen", expected=m.version) as d:
                edit.apply(d)
                self.assertEqual(d.source.sequence, 1)
                with self.assertRaises(ValueError):
                    edit.apply(d)
                self.assertEqual(
                    set(
                        dict(d.model.functions.by_id(fn.id).detail()["scalar_outputs"])
                    ),
                    {"head", "neck", "strength"},
                )
                self.assertEqual(len(d.model.applications), 2)
                self.assertEqual(
                    len(d.model.motions.by_id(shot.id).tracks.by_id(blink.id).keys), 7
                )
            self.assertEqual(len(s.model.motions), 1)
            s.undo()
            self.assertFalse(s.model.motions)

    def test_animation_ports_and_scopes(self):
        from zipzi import animation as a

        with self.factory() as runtime:
            s = runtime.sessions.create()
            model = scene(s)
            edit = model.edit()
            spec = v.ParameterCreateSpec(
                name="X", runtime_id="X", minimum=-1, maximum=1, default_value=0
            )
            p = edit.create_parameters(spec)["X"]
            other = model.edit().create_parameters(spec)["X"]
            with self.assertRaises(ValueError):
                edit.create_parameters(spec)
            fn = edit.define(
                "ports",
                inputs={
                    "id": a.axis(-1, 1),
                    "inputs": v.DomainValue(unit=v.Unit.DEGREES),
                },
            )
            angle = fn.curve("id", {0: 0, 1: 10}, unit=v.Unit.DEGREES)
            with self.assertRaises(ValueError):
                fn.curve("inputs", {0: 1}, unit=v.Unit.DEGREES)
            with self.assertRaises(ValueError):
                angle + fn.input("id")
            fn.export({"x-y": angle + fn.input("inputs"), "id": fn.input("id")})
            literal = v.FunctionValueConstant(unit=v.Unit.DEGREES, value=1)
            with self.assertRaises(ValueError):
                edit.call(fn, at="one", inputs={"id": other, "inputs": literal})
            call = edit.call(fn, at="one", inputs={"id": p, "inputs": literal})
            with self.assertRaises(ValueError):
                edit.rotate(model.bones["Head"], call["id"])
            edit.rotate(model.bones["Head"], call["x-y"])
            shot = edit.motion("test", fps=24, end_frame=12)
            with self.assertRaises(ValueError):
                shot.parameter(p, {0: 2})
            with self.assertRaises(ValueError):
                shot.parameter(p, {1: 0, 1.000000001: 1})
            shot.parameter(p, {0: 0, 12: 1})
            shot.bone(model.bones["Neck"], v.BoneChannel.ROTATION, {0: 0, 6: 4})
            with s.draft() as d:
                edit.apply(d)
                with self.assertRaises(zipzi.SdkFailure):
                    model.edit().apply(d)
                self.assertEqual(d.source.sequence, 1)
                d.cancel()
