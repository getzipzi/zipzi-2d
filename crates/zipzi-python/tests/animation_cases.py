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
