"""Shared observation diagnostics acceptance for Local and Connected runtime hosts."""

from dataclasses import replace
from pathlib import Path
import tempfile
from uuid import uuid4

from zipzi import values as v


def bind_test_triangle(session, bone):
    from zipzi.docs.recipes import create_scene

    _, mesh_id, _ = create_scene(session)
    (mesh,) = session.query(
        v.QueryObjects(addresses=(v.ObjectAddress(kind=v.ObjectKind.MESH, id=mesh_id),))
    ).records(v.Mesh)
    skin = v.MeshSkinning(
        vertices=tuple(
            v.MeshSkinVertex(
                vertex_id=vid,
                influences=(
                    v.MeshSkinInfluence(
                        id=1,
                        bind=v.BoneInfluence(
                            bone_id=bone.bone.id, weight=1, local=point
                        ),
                    ),
                ),
            )
            for vid, point in zip(mesh.vertex_ids, mesh.base_positions, strict=True)
        )
    )
    with session.draft("Bind triangle to the constrained joint") as draft:
        draft.apply(
            v.CommandPutMesh(value=replace(mesh, part_id=bone.part_id.value)),
            v.CommandSetMeshSkinning(mesh=mesh_id, binding=skin),
        )
    return v.SampleSkinWeights(mesh_id=mesh_id, vertex_ids=(1,))


class ObservationCases:
    def test_animation_export_keeps_frames_and_targets_on_the_host(self):
        import json
        from zipzi.docs.recipes import create_scene, read_all

        with tempfile.TemporaryDirectory() as folder, self.factory() as runtime:
            if "render_frames_v1" not in runtime.capabilities():
                self.skipTest("Host has no GPU rendering")
            session = runtime.sessions.create()
            create_scene(session)
            clip = str(uuid4())
            with session.draft("Create clip") as draft:
                draft.apply(v.CommandMotion(edit=v.MotionEditCreate(
                    id=clip, name="Clip", registration_id=str(uuid4()),
                    destination=v.MotionContainerRoot(),
                )))
            source = session.source
            scene = v.RenderSceneClip(clip=clip)
            render = v.RenderSettings(
                fps=v.RenderRate(num=24000, den=1001),
                range=v.RenderRangeSeconds(start=0, end=0.08),
                size=v.RenderSizePixels(width=32, height=24),
                framing=v.RenderFramingFixedRoi(rect=(-2, -2, 2, 2)),
            )
            output = v.RenderOutputFrames()
            with session.plan_render(scene, render, output, source=source) as job:
                plan = job.wait()
            self.assertTrue(plan.supported, plan.issues)
            self.assertEqual(plan.time.frame_count, 2)
            with session.preview_render(
                scene, render, output, 1,
                v.RenderPreviewViewOriginal(region=(1, 1, 15, 12)), source=source,
            ) as job:
                job.wait()
                with job.blob() as blob:
                    png = read_all(blob)
            self.assertEqual(png[16:24], bytes.fromhex("0000000e0000000b"))
            destination = Path(folder).resolve() / "frames"
            with session.render_frames(destination, scene, render, output, source=source) as job:
                receipt = job.wait()
                self.assertTrue(receipt.published)
                self.assertEqual(job.render_progress().encoded, 2)
            self.assertEqual(receipt.plan.source, source)
            self.assertEqual(session.source, source)
            self.assertEqual(
                sorted(path.name for path in destination.iterdir()),
                ["frame-000000.png", "frame-000001.png", "manifest.json"],
            )
            manifest = json.loads((destination / "manifest.json").read_bytes())
            self.assertEqual(manifest["plan"]["time"]["fps"], {"num": 24000, "den": 1001})

    def test_animation_movie_uses_the_host_encoder(self):
        from zipzi.docs.recipes import create_scene

        with tempfile.TemporaryDirectory() as folder, self.factory() as runtime:
            if "render_movie_v1" not in runtime.capabilities():
                self.skipTest("Host has no native movie export")
            session = runtime.sessions.create()
            create_scene(session)
            source = session.source
            scene = v.RenderScenePlayback()
            render = v.RenderSettings(
                fps=v.RenderRate(num=24000, den=1001),
                range=v.RenderRangeSeconds(start=0, end=0.12),
                size=v.RenderSizePixels(width=320, height=240),
                framing=v.RenderFramingFixedRoi(rect=(-2, -2, 2, 2)),
            )
            output = v.RenderOutputMovie(
                codec=v.RenderCodec.H264, quality=v.RenderQuality.STANDARD, background=(40, 50, 60),
            )
            with session.plan_render(scene, render, output, source=source) as job:
                plan = job.wait()
            self.assertTrue(plan.supported, plan.issues)
            self.assertEqual(plan.time.frame_count, 3)
            destination = Path(folder).resolve() / "测试.mp4"
            with session.render_movie(destination, scene, render, output, source=source) as job:
                receipt = job.wait()
                self.assertEqual(job.render_progress().encoded, 3)
            self.assertTrue(receipt.published)
            self.assertEqual(receipt.plan.source, source)
            self.assertEqual(receipt.plan.time, plan.time)
            self.assertEqual(receipt.plan.movie, plan.movie)
            self.assertEqual(receipt.plan.movie.codec, v.RenderCodec.H264)
            with destination.open("rb") as movie:
                self.assertEqual(movie.read(8)[4:], b"ftyp")

    def assert_bound_vertex_matches_pose(self, frame, bone_id):
        bone = next(b for b in frame["bones"] if b["bone_id"] == bone_id)
        (vertex,) = frame["skin_weights"]["vertices"]
        (bind,) = vertex["influences"]
        self.assertEqual(
            (bind["bone_id"], bind["weight"], bind["bind_local"]),
            (bone_id, 1, {"x": 1, "y": 0}),
        )
        for axis, key in enumerate(("x", "y")):
            world = bone["world"]
            self.assertAlmostEqual(
                vertex["position"][key],
                world["origin"][axis] + world["x_axis"][axis],
                places=5,
            )

    def test_transform_function_uses_current_target_and_mix(self):
        import json
        from zipzi.docs.recipes import read_all

        with tempfile.TemporaryDirectory() as folder, self.factory() as runtime:
            path = Path(folder).resolve() / "copy.json"
            path.write_text(
                """{
                "skeleton":{"spine":"4.3.26","images":"."},
                "bones":[{"name":"root"},{"name":"source","parent":"root","x":12},{"name":"copy","parent":"root","x":2}],
                "constraints":[{"type":"transform","name":"Follow","source":"source","bones":["copy"],
                "mixX":0.5,"properties":{"x":{"to":{"x":{}}}}}]
                }""",
                encoding="utf-8",
            )
            session = runtime.sessions.create()
            with session.import_project(path, v.ImportFormat.SPINE) as job:
                job.wait()
            (constraint,) = session.query(
                v.QueryCollection(kind=v.ObjectKind.SKELETAL_CONSTRAINT, offset=0, limit=10)
            ).records(v.RigConstraint)
            (row,) = session.query(v.QueryFunctionSources(object=constraint.bones[0])).value
            self.assertEqual(row["owner"], constraint.id)
            request = v.SampleRequest(
                input=v.SampleInputAnimation(times=(0.,), motions=(), physics=False),
                function_target=constraint.id,
            )
            with session.samples(request) as job:
                job.wait()
                with job.blob() as blob:
                    frame, = json.loads(read_all(blob))["frames"]
            step, = frame["function_trace"]["rig"]["solvers"]
            self.assertEqual(step["target"]["world"]["origin"][0], 12)
            self.assertEqual(step["before"][0]["world"]["origin"][0], 2)
            self.assertEqual(step["after"][0]["world"]["origin"][0], 7)

    def test_imported_ik_constraint_roundtrips_typed_query_and_edit(self):
        with tempfile.TemporaryDirectory() as folder, self.factory() as runtime:
            path = Path(folder).resolve() / "arm.json"
            path.write_text(
                """{
                "skeleton":{"spine":"4.3.26","images":"."},
                "bones":[{"name":"root"},{"name":"arm","parent":"root","length":1},{"name":"goal","parent":"root","y":2}],
                "constraints":[{"type":"ik","name":"Aim","bones":["arm"],"target":"goal"}]
            }""",
                encoding="utf-8",
            )
            session = runtime.sessions.create()
            with session.import_project(path, v.ImportFormat.SPINE) as job:
                job.wait()
            query = v.QueryCollection(
                kind=v.ObjectKind.SKELETAL_CONSTRAINT, offset=0, limit=10
            )
            (constraint,) = session.query(query).records(v.RigConstraint)
            self.assertEqual(
                constraint.kind, v.ConstraintKindIk(scale_y=v.ScaleYMode.NONE)
            )
            updated = replace(
                constraint, kind=v.ConstraintKindIk(scale_y=v.ScaleYMode.VOLUME)
            )
            with session.draft("Update IK") as draft:
                draft.apply(
                    v.CommandRig(edit=v.RigEditPutConstraint(constraint=updated))
                )
            self.assertEqual(session.query(query).records(v.RigConstraint), (updated,))

            import json
            from zipzi.docs.recipes import read_all

            (arm,) = session.query(
                v.QueryObjects(
                    addresses=(
                        v.ObjectAddress(kind=v.ObjectKind.BONE, id=constraint.bones[0]),
                    )
                )
            ).records(v.BoneRecord)
            weights = bind_test_triangle(session, arm)
            selection = v.BoneSelection(ids=constraint.bones)
            request = v.SampleRequest(
                input=v.SampleInputParameters(values=({},)),
                bones=selection,
                skin_weights=weights,
                queries=(v.SpatialQueryBoneConstraints(selection=selection),),
            )

            def trace():
                with session.samples(request) as job:
                    job.wait()
                    with job.blob() as blob:
                        frame = json.loads(read_all(blob))["frames"][0]
                self.assert_bound_vertex_matches_pose(frame, arm.bone.id)
                return frame["spatial"][0]["value"]

            (entry,) = trace()
            self.assertEqual(
                (entry["constraint_id"], entry["target_id"], entry["bone_ids"]),
                (constraint.id, constraint.target, list(constraint.bones)),
            )
            self.assertGreater(
                {c["channel"]: c["value"] for c in entry["channels"]}["mix"], 0
            )
            with session.draft("Mute aim") as draft:
                draft.apply(
                    v.CommandRig(
                        edit=v.RigEditPutConstraint(
                            constraint=replace(
                                updated, setup={**updated.setup, "mix": 0}
                            )
                        )
                    )
                )
            self.assertEqual(trace(), [])

    def test_bone_chain_pose_picking_and_png(self):
        import json
        from zipzi.docs.recipes import observation_packets, read_all

        with self.factory() as runtime:
            session = runtime.sessions.create()
            pose = v.SampleInputParameters(values=({},))

            def sample(selection, queries=(), source=None):
                with session.samples(
                    v.SampleRequest(input=pose, bones=selection, queries=queries),
                    source=source,
                ) as job:
                    job.wait()
                    with job.blob() as blob:
                        return json.loads(read_all(blob))["frames"][0]

            self.assertEqual(sample(v.BoneSelection())["bones"], [])
            part, upper, fore = (str(uuid4()) for _ in range(3))
            setup = v.BoneLocal(
                x=0, y=0, rotation=0, scale_x=1, scale_y=1, shear_x=0, shear_y=0
            )
            with session.draft("Bent elbow") as draft:
                draft.apply(
                    v.CommandCreatePart(
                        value=v.Part(
                            id=part,
                            runtime_id=part,
                            name="Arm",
                            parent_id="",
                            enabled=True,
                            draw_order=0,
                        )
                    ),
                    v.CommandCreateBone(
                        part_id=v.PartId(value=part),
                        bone=v.Bone(
                            id=upper,
                            name="Upper",
                            length=2,
                            inherit=v.Inherit.NORMAL,
                            setup=setup,
                        ),
                    ),
                    v.CommandCreateBone(
                        part_id=v.PartId(value=part),
                        bone=v.Bone(
                            id=fore,
                            parent_id=v.SpaceParentIdBone(value=upper),
                            name="Forearm",
                            length=1,
                            inherit=v.Inherit.NORMAL,
                            setup=replace(setup, x=2, rotation=90),
                        ),
                    ),
                )
            chain = v.BoneSelection(ids=(upper,), include_descendants=True)
            frame = sample(
                chain,
                (
                    v.SpatialQueryBoneBounds(selection=chain),
                    v.SpatialQueryBoneHits(selection=chain, point=(2, 0), radius=0.01),
                ),
            )
            arm, wrist = frame["bones"]
            self.assertEqual(
                [arm["bone_id"], wrist["bone_id"], wrist["parent_id"]],
                [upper, fore, {"kind": "bone", "value": upper}],
            )
            self.assertEqual(wrist["world"]["origin"], [2, 0])
            self.assertAlmostEqual(wrist["tip"][0], 2)
            self.assertAlmostEqual(wrist["tip"][1], 1)
            bounds, hits = [q["value"] for q in frame["spatial"]]
            self.assertEqual(bounds, [0, 0, 2, 1])
            self.assertEqual([hit["bone_id"] for hit in hits], [upper, fore])
            self.assertEqual(sample(v.BoneSelection(ids=()))["bones"], [])
            if "gpu_observation" in runtime.capabilities():
                view = v.ObservationView(width=80, height=48, roi=(-1, -1, 4, 2))

                def render(view):
                    with session.observe(pose, view) as job:
                        job.wait()
                        with job.blob() as blob:
                            return observation_packets(read_all(blob))[0]

                clean, blank = render(view)
                header, overlay = render(
                    replace(view, bones=v.BoneOverlay(selection=chain, labels=True))
                )
                self.assertNotEqual(overlay, blank)
                self.assertNotEqual(header["input_sha256"], clean["input_sha256"])
                self.assertEqual(header["bones"]["selected_count"], 2)
                from zipzi.inspection import pick_bones, preview_bone_chain

                pick_view = replace(view, bones=v.BoneOverlay(selection=chain, pickable=True))
                packet = render(pick_view)
                self.assertEqual(packet[1], render(replace(view, bones=v.BoneOverlay(selection=chain)))[1])
                with self.assertRaisesRegex(ValueError, "pickable"):
                    pick_bones((clean, blank), 0, 0)
                for x, y, radius in [(80, 0, 1), (0, -1, 0), (0, 0, -1), (0, 0, float("nan"))]:
                    with self.assertRaises(ValueError):
                        pick_bones(packet, x, y, radius_px=radius)
                self.assertEqual(pick_bones(packet, 1, 1), ())
                # The child's pivot sits exactly on the parent's tip in this view.
                hits = pick_bones(packet, 48, 32)
                self.assertEqual([h.bone_id for h in hits], [fore, upper])
                self.assertEqual((hits[0].parent_id, hits[0].part, hits[0].distance_px), (v.SpaceParentIdBone(value=upper), "handle", 0))
                self.assertEqual(pick_bones(packet, 32, 32, radius_px=0)[0].part, "shaft")
                sub_header, sub_png = preview_bone_chain(session, packet, fore)
                self.assertEqual(sub_header["bones"]["options"]["selection"]["ids"], [fore])
                self.assertEqual(sub_header["view"], packet[0]["view"])
                self.assertEqual(sub_png, render(replace(view, bones=v.BoneOverlay(selection=v.BoneSelection(ids=(fore,)))))[1])
                self.assertEqual(preview_bone_chain(session, packet, upper)[1], packet[1])
                with self.assertRaisesRegex(ValueError, "not a pick target"):
                    preview_bone_chain(session, packet, str(uuid4()))
                # A fork terminates a chain, even when its child lies off screen.
                with session.draft("Branch for picking") as fork:
                    fork.apply(v.CommandCreateBone(
                        part_id=v.PartId(value=part), bone=v.Bone(id=str(uuid4()), parent_id=v.SpaceParentIdBone(value=upper),
                        name="Branch", length=1, inherit=v.Inherit.NORMAL, setup=replace(setup, x=32)),
                    ))
                    source = v.QuerySourceDraft(value=fork.source)
                    with session.observe(pose, pick_view, source=source) as job:
                        job.wait()
                        with job.blob() as blob:
                            (branched,) = observation_packets(read_all(blob))
                    fork_preview, _ = preview_bone_chain(session, branched, upper)
                    self.assertEqual(fork_preview["source"], source.to_wire())
                    self.assertEqual(fork_preview["bones"]["options"]["selection"]["ids"], [upper])
                    fork.cancel()
                from PIL import Image
                from io import BytesIO

                self.assertEqual(render(view), (clean, blank))
                for width, height, roi in [(80, 48, view.roi), (64, 96, (1, -1, 3, 2))]:
                    projection, diagram = render(
                        replace(
                            view,
                            width=width,
                            height=height,
                            roi=roi,
                            bones=v.BoneOverlay(selection=chain),
                        )
                    )
                    mapping = projection["view"]
                    ox, oy = mapping["offset"]
                    with Image.open(BytesIO(diagram)) as pixels:
                        def projected(point):
                            x, y = point
                            return round(x * mapping["scale"] + ox), round(oy - y * mapping["scale"])

                        # The connected elbow has one open pivot; the shaft ends at the fingertip.
                        x, y = projected(wrist["world"]["origin"])
                        self.assertEqual(pixels.getpixel((x, y))[3], 0)
                        self.assertIsNotNone(pixels.crop((x - 4, y - 4, x + 5, y + 5)).getbbox())
                        x, y = projected(wrist["tip"])
                        self.assertIsNotNone(pixels.crop((x - 1, y - 1, x + 2, y + 2)).getbbox())
                layer = v.BoneOverlay(selection=chain, skeleton_only=True)
                diagram_view = replace(view, width=400, height=240, bones=layer)
                header, png = render(diagram_view)
                ox, oy = header["view"]["offset"]
                scale = header["view"]["scale"]
                with Image.open(BytesIO(png)) as image:
                    def shaft_width(x):
                        col = round(ox + x * scale)
                        return sum(image.getpixel((col, round(oy) + dy))[3] > 0 for dy in range(-12, 13))

                    self.assertTrue(10 <= shaft_width(0.25) <= 20)
                    self.assertGreater(shaft_width(0.25), shaft_width(1.6))
                    alpha = image.getpixel((round(ox + 0.25 * scale), round(oy)))[3]
                    self.assertTrue(160 <= alpha < 210)

                # A filtered child's color is the same as in the full chain.
                colors = replace(layer, color_by_chain=True)
                _, both = render(replace(diagram_view, bones=colors))
                child_layer = replace(colors, selection=v.BoneSelection(ids=(fore,)))
                _, child = render(replace(diagram_view, bones=child_layer))
                with Image.open(BytesIO(both)) as all_pixels, Image.open(BytesIO(child)) as child_pixels:
                    at = (round(ox + 2 * scale), round(oy - 0.25 * scale))
                    self.assertEqual(all_pixels.getpixel(at), child_pixels.getpixel(at))
                    red, green, _, alpha = child_pixels.getpixel(at)
                    self.assertGreater(alpha, 0)
                    self.assertGreater(green, red)
            with session.draft("Mirrored zero-length wrist") as draft:
                draft.apply(
                    v.CommandPutBone(
                        bone=v.Bone(
                            id=fore,
                            parent_id=v.SpaceParentIdBone(value=upper),
                            name="Forearm",
                            length=0,
                            inherit=v.Inherit.NORMAL,
                            setup=replace(setup, x=2, scale_x=-1),
                        ),
                        display=v.BoneDisplay(hidden=True),
                    )
                )
                frozen = v.QuerySourceDraft(value=draft.source)
                hit_query = v.SpatialQueryBoneHits(
                    selection=chain, point=(2, 0), radius=0
                )
                for _ in range(2):
                    hits = sample(None, (hit_query,), frozen)["spatial"][0]["value"]
                    self.assertEqual([hit["bone_id"] for hit in hits], [upper, fore])
                    self.assertTrue(all(hit["closest"] == [2, 0] for hit in hits))
                with session.samples(
                    v.SampleRequest(input=pose, bones=chain), source=frozen
                ) as job:
                    draft.apply(
                        v.CommandPutBone(
                            bone=v.Bone(
                                id=fore,
                                parent_id=v.SpaceParentIdBone(value=upper),
                                name="Forearm",
                                length=4,
                                inherit=v.Inherit.NORMAL,
                                setup=replace(setup, x=2),
                            )
                        )
                    )
                    job.wait()
                    with job.blob() as blob:
                        candidate = json.loads(read_all(blob))
                mirrored = candidate["frames"][0]["bones"][1]
                self.assertEqual(candidate["source"], frozen.to_wire())
                self.assertTrue(mirrored["hidden"])
                self.assertLess(mirrored["world"]["x_axis"][0], 0)
                self.assertEqual(mirrored["tip"], mirrored["world"]["origin"])

            with session.draft("Reflect the parent of the hidden forearm") as draft:
                draft.apply(
                    v.CommandPutBone(
                        bone=v.Bone(
                            id=upper,
                            name="Upper",
                            length=2,
                            inherit=v.Inherit.NORMAL,
                            setup=replace(setup, scale_x=-1),
                        )
                    ),
                    v.CommandPutBone(
                        bone=v.Bone(
                            id=fore,
                            parent_id=v.SpaceParentIdBone(value=upper),
                            name="Forearm",
                            length=1,
                            inherit=v.Inherit.NORMAL,
                            setup=replace(setup, x=2),
                        ),
                        display=v.BoneDisplay(hidden=True),
                    ),
                )
            if "gpu_observation" in runtime.capabilities():
                from zipzi import SdkFailure

                self.assertEqual(pick_bones(packet, 48, 32)[0].bone_id, fore)
                with self.assertRaises(SdkFailure) as stale:
                    preview_bone_chain(session, packet, fore)
                self.assertEqual(stale.exception.code, "STALE_SOURCE")
            only_fore = v.BoneSelection(ids=(fore,))
            (child,) = sample(only_fore)["bones"]
            self.assertEqual(
                (child["world"]["origin"], child["tip"]), ([-2, 0], [-3, 0])
            )
            if "gpu_observation" in runtime.capabilities():
                reflected = v.ObservationView(width=64, height=32, roi=(-4, -1, 0, 1))
                layer = v.BoneOverlay(selection=only_fore, skeleton_only=True)
                self.assertEqual(
                    render(reflected)[1], render(replace(reflected, bones=layer))[1]
                )
                header, visible = render(
                    replace(reflected, bones=replace(layer, include_hidden=True))
                )
                m = header["view"]
                with Image.open(BytesIO(visible)) as pixels:
                    x = round(m["offset"][0] - 3 * m["scale"])
                    y = round(m["offset"][1])
                    self.assertIsNotNone(pixels.crop((x - 1, y - 1, x + 2, y + 2)).getbbox())

                # An authored zero-length controller keeps its color, size and rotation.
                def controller(display):
                    with session.draft("Style wrist controller") as draft:
                        draft.apply(v.CommandPutBone(
                            bone=v.Bone(id=fore, parent_id=v.SpaceParentIdBone(value=upper), name="Wrist", length=0,
                                        inherit=v.Inherit.NORMAL, setup=replace(setup, x=2)),
                            display=display,
                        ))
                    return render(replace(reflected, bones=replace(layer, color_by_chain=True)))

                style = v.BoneDisplay(icon="arrowRight", color=0xFF2030FF)
                h1, horizontal = controller(style)
                h2, vertical = controller(replace(style, icon_rotation=90))
                _, large = controller(replace(style, icon_size=2))
                for data, is_horizontal in [(horizontal, True), (vertical, False)]:
                    with Image.open(BytesIO(data)) as pixels:
                        left, top, right, bottom = pixels.getbbox()
                        self.assertEqual(right - left > bottom - top, is_horizontal)
                        self.assertTrue(any(
                            red > 2 * green and alpha > 128
                            for red, green, _, alpha in pixels.get_flattened_data()
                        ))
                self.assertNotEqual(h1["input_sha256"], h2["input_sha256"])
                with Image.open(BytesIO(horizontal)) as small, Image.open(BytesIO(large)) as big:
                    self.assertGreater(big.crop(big.getbbox()).width, small.crop(small.getbbox()).width)
                # Frame the same controller at a fixed PNG size. Tightening the ROI
                # enlarges the handle, while extreme zoom leaves the artwork visible.
                controller(style)
                widths = []
                for span in (640, 160, 16):
                    half_height = span * 0.3
                    view = replace(
                        reflected, width=400, height=240, bones=layer,
                        roi=(-2 - span / 2, -half_height, -2 + span / 2, half_height),
                    )
                    with Image.open(BytesIO(render(view)[1])) as pixels:
                        left, _, right, _ = pixels.getbbox()
                        widths.append(right - left)
                overview, close_up, extreme = widths
                self.assertGreaterEqual(overview, 10)
                self.assertGreater(close_up, 1.5 * overview)
                self.assertEqual(extreme, close_up)
                for invisible in [replace(style, icon_size=0), replace(style, color=0xFF203000)]:
                    with Image.open(BytesIO(controller(invisible)[1])) as pixels:
                        self.assertIsNone(pixels.getbbox())

    def test_skin_weight_packets_and_vertex_details_share_the_frozen_mesh(self):
        import json
        from zipzi.docs.recipes import create_scene, observation_packets, read_all

        with self.factory() as runtime:
            session = runtime.sessions.create()
            parameter, mesh, _ = create_scene(session)
            part, other_part, bone, other = (str(uuid4()) for _ in range(4))
            local = v.BoneLocal(
                x=0, y=0, rotation=0, scale_x=1, scale_y=1, shear_x=0, shear_y=0
            )
            address = v.ObjectAddress(kind=v.ObjectKind.MESH, id=mesh)
            (authored,) = session.query(v.QueryObjects(addresses=(address,))).records(
                v.Mesh
            )
            rows = []
            for i, point in zip(
                authored.vertex_ids, authored.base_positions, strict=True
            ):
                binds = (
                    (
                        (bone, 0.15),
                        (bone, 0.25),
                        (other, 0.60),
                        (other, 0.0),
                        (bone, 0.0),
                    )
                    if i == 0
                    else ((other, 1.0),)
                )
                rows.append(
                    v.MeshSkinVertex(
                        vertex_id=i,
                        influences=tuple(
                            v.MeshSkinInfluence(
                                id=j + 11,
                                bind=v.BoneInfluence(
                                    bone_id=b,
                                    weight=w,
                                    local=replace(point, x=(0.25, -0.15)[j])
                                    if i == 0 and j < 2
                                    else point,
                                ),
                            )
                            for j, (b, w) in enumerate(binds)
                        ),
                    )
                )
            with session.draft("Bind triangle") as draft:
                draft.apply(
                    v.CommandCreatePart(value=v.Part(
                        id=other_part, runtime_id=other_part, name="Other",
                        parent_id="", enabled=True, draw_order=0,
                    )),
                    v.CommandCreatePart(
                        value=v.Part(
                            id=part,
                            runtime_id=part,
                            name="Arm",
                            parent_id="",
                            enabled=True,
                            draw_order=0,
                        )
                    ),
                    *(
                        v.CommandCreateBone(
                            part_id=v.PartId(value=part if b == bone else other_part),
                            bone=v.Bone(
                                id=b,
                                name=b,
                                length=1,
                                inherit=v.Inherit.NORMAL,
                                setup=local,
                            ),
                        )
                        for b in (bone, other)
                    ),
                    v.CommandPutMesh(value=replace(authored, part_id=part)),
                    v.CommandSetMeshSkinning(
                        mesh=mesh,
                        binding=v.MeshSkinning(vertices=tuple(reversed(rows))),
                    ),
                )
            pose = v.SampleInputParameters(values=({},))
            source = session.source
            request = v.SampleRequest(
                input=pose,
                skin_weights=v.SampleSkinWeights(
                    mesh_id=mesh, vertex_ids=(2, 0), trace=True
                ),
            )
            with session.samples(request, source=source) as job:
                job.wait()
                with job.blob() as blob:
                    frame = json.loads(read_all(blob))["frames"][0]
            trace = frame["vertex_trace"]
            self.assertEqual(trace["vertex_ids"], [2, 0])
            self.assertEqual(trace["stages"][-1]["stage"], "after_space_parent")
            details = frame["skin_weights"]
            self.assertEqual(details["binding"], "weighted")
            self.assertEqual([r["vertex_id"] for r in details["vertices"]], [2, 0])
            self.assertAlmostEqual(details["vertices"][0]["position"]["x"], 0)
            self.assertAlmostEqual(details["vertices"][0]["position"]["y"], 1)
            influences = details["vertices"][1]["influences"]
            self.assertEqual(
                [i["influence_id"] for i in influences], [11, 12, 13, 14, 15]
            )
            selected = sum(i["weight"] for i in influences if i["bone_id"] == bone)
            self.assertAlmostEqual(selected, 0.4)
            if "gpu_observation" in runtime.capabilities():
                view = v.ObservationView(width=32, height=32, roi=(0, 0, 1, 1))

                def render(view, snapshot=source):
                    with session.observe(pose, view, source=snapshot) as job:
                        job.wait()
                        with job.blob() as blob:
                            return observation_packets(read_all(blob))[0]

                clean, picture = render(view)
                header, heat = render(
                    replace(
                        view,
                        skin_weights=v.ObservationSkinWeights(
                            mesh_id=mesh, bone_id=bone
                        ),
                    )
                )
                self.assertNotIn("diagnostics_version", clean)
                self.assertEqual(frame["diagnostics_version"], 1)
                self.assertEqual(
                    header["diagnostics_version"], frame["diagnostics_version"]
                )
                self.assertNotIn("skin_weights", clean)
                self.assertEqual(header["skin_weights"]["positive_vertices"], 1)
                self.assertEqual(header["skin_weights"]["min_weight"], 0)
                self.assertAlmostEqual(header["skin_weights"]["max_weight"], selected)
                self.assertNotEqual(header["input_sha256"], clean["input_sha256"])
                self.assertNotEqual(picture, heat)
                from PIL import Image
                from io import BytesIO

                with Image.open(BytesIO(heat)) as image:
                    # Pixel center maps to (1/64,1/64), with barycentric weight 31/32 at vertex 0.
                    red = round(255 * selected * 31 / 32)
                    rgba = image.getpixel((0, 31))
                    self.assertEqual(
                        rgba,
                        (
                            (red * 192 + 255 * 63 + 127) // 255,
                            0,
                            ((255 - red) * 192 + 127) // 255,
                            255,
                        ),
                    )

                import math

                full_view = replace(view, width=128, height=128, roi=(-0.5, -0.5, 1.5, 1.5))
                options = v.ObservationSkinWeights(mesh_id=mesh)
                surface, mixed = render(replace(full_view, skin_weights=options))
                meta = surface["skin_weights"]
                self.assertEqual(meta["vertex_count"], 3)
                self.assertEqual(meta["positive_vertices"], 3)
                self.assertAlmostEqual(meta["min_weight"], 1.0)
                self.assertAlmostEqual(meta["max_weight"], 1.0)
                palette = meta["palette"]
                colors = {entry["bone_id"]: tuple(entry["rgb"]) for entry in palette}
                self.assertEqual(set(colors), {bone, other})
                # At (48.5, 79.5), vertex 0 contributes 31/64. The other two are bound to 'other'.
                with Image.open(BytesIO(mixed)) as image:
                    vertex = [round(a * selected + b * (1 - selected))
                              for a, b in zip(colors[bone], colors[other], strict=True)]
                    rgb = [round((31 * a + 33 * b) / 64)
                           for a, b in zip(vertex, colors[other], strict=True)]
                    for value, expected, base in zip(image.getpixel((48, 79)), rgb, (255, 0, 0)):
                        self.assertAlmostEqual(value, (expected * 224 + base * 31) / 255, delta=1)

                from zipzi.inspection import vertex_weight_pies

                pie_view = replace(full_view, skin_weights=options, topology=v.TopologyOverlay(vertices=True))
                packet = render(pie_view)

                def sample_vertices(vertex_ids):
                    request = v.SampleRequest(
                        input=pose, skin_weights=v.SampleSkinWeights(mesh_id=mesh, vertex_ids=vertex_ids)
                    )
                    with session.samples(request, source=source) as job:
                        job.wait()
                        with job.blob() as blob:
                            return json.loads(read_all(blob))

                weights_payload = sample_vertices(authored.vertex_ids)
                pies = vertex_weight_pies(packet, weights_payload)
                first = sample_vertices(authored.vertex_ids[:1])
                remaining = sample_vertices(authored.vertex_ids[1:])
                self.assertEqual(pies, vertex_weight_pies(packet, first, remaining))
                with self.assertRaisesRegex(ValueError, "different sources"):
                    vertex_weight_pies(packet, dict(weights_payload, content="stale"))
                wrong_time = dict(weights_payload["frames"][0], animation={"time": 1.0})
                with self.assertRaisesRegex(ValueError, "same mesh and pose"):
                    vertex_weight_pies(packet, dict(weights_payload, frames=[wrong_time]))
                with Image.open(BytesIO(pies)) as image:
                    for deg in range(10, 360, 20):
                        angle = math.radians(deg)
                        fraction = selected if palette[0]["bone_id"] == bone else 1 - selected
                        entry = palette[int(deg / 360 >= fraction)]
                        point = (32 + round(4 * math.sin(angle)), 96 - round(4 * math.cos(angle)))
                        self.assertEqual(image.getpixel(point), (*entry["rgb"], 255))
                    self.assertEqual(image.getpixel((96, 96)), (*colors[other], 255))
                    self.assertEqual(image.getpixel((32, 32)), (*colors[other], 255))
                    self.assertEqual(image.getpixel((38, 96)), (26, 31, 40, 255))

                with session.draft("Hide the weighted Slot attachment") as draft:
                    slot, placeholder, skin = (str(uuid4()) for _ in range(3))
                    edits = (
                        v.RigEditCreateSlot(id=slot, bone=bone, name="Attachment", placeholders=(v.Placeholder(id=placeholder, name="Attachment"),), setup_placeholder_id=placeholder),
                        v.RigEditCreateSkin(id=skin, name="Default"),
                        v.RigEditSetSkinMapping(skin=skin, slot=slot, placeholder=placeholder,
                                                target=v.SkinMappingTargetMesh(value=mesh)),
                        v.RigEditSetSlotPlaceholder(slot=slot, placeholder=None),
                    )
                    draft.apply(*(v.CommandRig(edit=edit) for edit in edits))
                    clip = str(uuid4())
                    attachment = v.TrackData(
                        binding=v.TrackBindingProperty(
                            key=v.PropertyKeySelection(member=v.StepTargetAttachment(slot=slot)),
                            contribution=v.Contribution.SELECTION,
                        ),
                        id=str(uuid4()), extensions={},
                        content=v.TrackContentAttachment(keys=(
                            v.AttachmentKey(id=str(uuid4()), time=0, placeholder_id=placeholder),
                            v.AttachmentKey(id=str(uuid4()), time=0.5, placeholder_id=None),
                        )),
                    )
                    draft.apply(v.CommandMotion(edit=v.MotionEditCreate(
                        id=clip, name="Switch attachment", registration_id=str(uuid4()),
                        destination=v.MotionContainerRoot(),
                    )))
                    address = v.ObjectAddress(kind=v.ObjectKind.MOTION, id=clip)
                    (motion,) = session.query(
                        v.QueryObjects(addresses=(address,)), source=v.QuerySourceDraft(value=draft.source)
                    ).records(v.MotionClip)
                    draft.apply(v.CommandPutMotion(value=replace(
                        motion, duration=1, looping=False, fade_in=0, fade_out=0, skeletal_binding=motion.name, tracks=(attachment,)
                    )))
                    candidate = v.QuerySourceDraft(value=draft.source)
                    from zipzi.inspection import compare_geometry, geometry_samples, scan_interval

                    replay = v.SampleInputAnimation(times=(0.2, 0.8), motions=((clip, 0),))
                    active_frame, hidden_frame = geometry_samples(session, replay, source=candidate)
                    self.assertTrue(active_frame["meshes"][mesh]["visible"])
                    self.assertFalse(hidden_frame["meshes"][mesh]["visible"])
                    scan = scan_interval(
                        session, lambda t: replace(replay, times=(t,)), 0.2, 0.8, budget=3, source=candidate
                    )
                    self.assertEqual([s["position"] for s in scan["samples"]], [0.2, 0.5, 0.8])
                    compared = compare_geometry(active_frame, hidden_frame)["meshes"][mesh]
                    self.assertEqual(compared["status"], "matched")
                    self.assertEqual(len(compared["triangles"]), 1)
                    for include in (False, True):
                        hidden, png = render(replace(full_view, skin_weights=replace(
                            options, include_hidden=include)), candidate)
                        self.assertFalse(hidden["skin_weights"]["visible"])
                        with Image.open(BytesIO(png)) as image:
                            self.assertEqual(image.getpixel((48, 79))[3], 224 if include else 0)
                    draft.cancel()

                with session.draft("Preview unbinding") as draft:
                    draft.apply(v.CommandSetMeshSkinning(mesh=mesh, binding=None))
                    candidate = v.QuerySourceDraft(value=draft.source)
                    weights_view = replace(
                        view,
                        skin_weights=v.ObservationSkinWeights(
                            mesh_id=mesh, bone_id=bone
                        ),
                    )
                    empty, empty_png = render(
                        replace(view, skin_weights=options), candidate
                    )
                    self.assertEqual(empty["skin_weights"]["palette"], [])
                    self.assertEqual(empty["skin_weights"]["positive_vertices"], 0)
                    self.assertEqual(empty_png, picture)
                    with session.observe(pose, weights_view, source=candidate) as job:
                        draft.cancel()
                        job.wait()
                        with job.blob() as blob:
                            ((frozen, unbound),) = observation_packets(read_all(blob))
                self.assertEqual(frozen["source"], candidate.to_wire())
                self.assertEqual(frozen["skin_weights"]["binding"], "unweighted")
                self.assertIsNone(frozen["skin_weights"]["max_weight"])
                self.assertEqual(unbound, picture)
                self.assertEqual(render(weights_view)[1], heat)

            self.assertEqual(influences[0]["bind_local"]["x"], 0.25)
            self.assertAlmostEqual(influences[1]["bind_local"]["x"], -0.15)
            first, last, lift, reach = (str(uuid4()) for _ in range(4))
            with session.draft("Drive the weighted sleeve") as draft:
                draft.apply(
                    v.CommandCreateSceneBinding(
                        value=v.SceneBinding(
                            id=str(uuid4()),
                            axes=(
                                v.BindingAxis(
                                    id=str(uuid4()),
                                    parameter_id=parameter,
                                    samples=(
                                        v.BindingSample(id=first, value=0),
                                        v.BindingSample(id=last, value=1),
                                    ),
                                ),
                            ),
                            track=v.SceneTrackProperties(value=v.ShapeSamples(
                                target=v.SpaceParentIdBone(value=bone), domain=False,
                                ports={"x": "x"},
                                outputs={"x": v.ColumnCoordinate(values=(local.x, 2.0))},
                            )),
                        )
                    )
                )
                for clip, joint, channel in (
                    (lift, bone, v.BoneChannel.Y),
                    (reach, other, v.BoneChannel.X),
                ):
                    track = str(uuid4())
                    draft.apply(
                        v.CommandMotion(
                            edit=v.MotionEditCreate(
                                id=clip,
                                name=clip,
                                registration_id=str(uuid4()),
                                destination=v.MotionContainerRoot(),
                            )
                        )
                    )
                    for t, value in ((0, 0), (1, 4)):
                        draft.apply(
                            v.CommandMotionCurve(
                                clip=clip,
                                edit=v.MotionCurveEditWriteBoneKey(
                                    bone=joint,
                                    channel=channel,
                                    track_id=track,
                                    key_id=str(uuid4()),
                                    time=t,
                                    value=value,
                                ),
                            )
                        )
            for poses in (
                v.SampleInputParameters(values=({parameter: 0.5},)),
                v.SampleInputAnimation(
                    times=(0.25, 0.5, 0.75), motions=((lift, 0), (reach, 0.3))
                ),
            ):
                with session.samples(
                    replace(request, input=poses, bones=v.BoneSelection())
                ) as job:
                    job.wait()
                    with job.blob() as blob:
                        frames = json.loads(read_all(blob))["frames"]
                for observed in frames:
                    worlds = {row["bone_id"]: row["world"] for row in observed["bones"]}
                    vertex = observed["skin_weights"]["vertices"][1]
                    for axis, key in enumerate(("x", "y")):
                        expected = 0
                        for influence in vertex["influences"]:
                            world = worlds[influence["bone_id"]]
                            point = influence["bind_local"]
                            expected += influence["weight"] * (
                                world["origin"][axis]
                                + point["x"] * world["x_axis"][axis]
                                + point["y"] * world["y_axis"][axis]
                            )
                        self.assertAlmostEqual(
                            vertex["position"][key], expected, places=5
                        )
                if isinstance(poses, v.SampleInputParameters):
                    self.assertAlmostEqual(worlds[bone]["origin"][0], 1)
                else:
                    self.assertGreater(
                        frames[0]["skin_weights"]["vertices"][1]["position"]["y"], 0
                    )
                    self.assertGreater(worlds[other]["origin"][0], 0)

            with session.draft("Rigid bone parent") as draft:
                draft.apply(
                    v.CommandSetMeshSkinning(mesh=mesh, binding=None),
                    v.CommandPutMesh(
                        value=replace(
                            authored,
                            part_id=part,
                            parent_id=v.SpaceParentIdBone(value=bone),
                        )
                    ),
                )
            with session.samples(request) as job:
                job.wait()
                with job.blob() as blob:
                    rigid = json.loads(read_all(blob))["frames"][0]["skin_weights"]
            self.assertEqual(
                (rigid["binding"], rigid["parent_bone_id"]), ("rigid_parent", bone)
            )
            self.assertTrue(all(not item["influences"] for item in rigid["vertices"]))

    def test_target_pixels_framing_and_reference_comparison(self):
        from zipzi.docs.recipes import create_scene, observation_packets, read_all
        from zipzi.inspection import (
            compare_packets,
            compare_geometry,
            geometry_samples,
            observe_framed,
            scan_interval,
        )

        with self.factory() as runtime:
            session = runtime.sessions.create()
            parameter, mesh, _ = create_scene(session)
            pose = v.SampleInputParameters(values=({},))
            target = v.ObjectTargetMesh(value=mesh)
            (shot,) = geometry_samples(session, pose)
            self.assertEqual(
                compare_geometry(shot, shot)["meshes"][mesh]["displacement"][0], (0, 0)
            )
            scan = scan_interval(
                session,
                lambda x: v.SampleInputParameters(values=({parameter: x},)),
                -1.0,
                1.0,
                budget=3,
            )
            self.assertEqual([s["position"] for s in scan["samples"]], [-1, 0, 1])
            if "gpu_observation" not in runtime.capabilities():
                self.skipTest("CPU-only host")
            view = v.ObservationView(width=16, height=16, roi=(0, 0, 1, 1))

            def packet(options):
                with session.observe(pose, replace(view, diagnostics=options)) as job:
                    job.wait()
                    with job.blob() as blob:
                        return observation_packets(read_all(blob))[0]

            options = v.ObservationDiagnostics(
                isolate=(target,),
                pixels=v.ObservationPixels(
                    region=(2, 13, 3, 14), threshold=1, without_mesh=mesh
                ),
            )
            picture = packet(options)
            pixel = picture[0]["diagnostics"]["pixels"]
            self.assertEqual(pixel["front_mesh_id"], mesh)
            self.assertEqual(pixel["rgba"], [255, 0, 0, 255])
            self.assertEqual(pixel["layers"][0]["visible_runs"], [[13, 2, 3]])
            self.assertEqual(pixel["without_mesh"]["changed_pixels"], 1)
            blank = packet(replace(options, isolate=(), pixels=None))
            diff = compare_packets(blank, picture, region=(2, 13, 3, 14))
            self.assertEqual(diff["inside"]["count"], 1)
            self.assertGreater(diff["outside"]["count"], 0)
            self.assertEqual(compare_packets(picture, picture)["changed"]["count"], 0)
            self.assertEqual(
                compare_packets(({}, picture[1]), picture)["status"],
                "registration_required",
            )
            for visible in [None, (0, 0, 16, 16)]:
                ((framing, framed),) = observe_framed(
                    session,
                    pose,
                    view,
                    v.SpatialQueryBounds(targets=(target,)),
                    follow=True,
                    visible_region=visible,
                )
                self.assertEqual(framing["status"], "follow")
                self.assertIsNotNone(framed)

            foreground, blue = str(uuid4()), str(uuid4())
            points = (v.Vec2(x=0, y=0), v.Vec2(x=1, y=0), v.Vec2(x=0, y=1))
            geometry = v.MeshGeometry(
                vertex_ids=(0, 1, 2),
                positions=points,
                uvs=points,
                triangles=((0, 1, 2),),
            )
            with session.draft("Translucent foreground") as draft:
                draft.apply(
                    v.CommandCreateAsset(id=blue, name="Translucent blue"),
                    v.CommandReplaceImage(
                        id=blue,
                        input=v.ImageInputRgba(
                            width=1, height=1, bytes=(0, 0, 255, 128)
                        ),
                    ),
                    v.CommandCreateMesh(
                        spec=v.MeshCreateSpec(
                            id=foreground,
                            name="Foreground",
                            geometry=geometry,
                            texture_asset_id=blue,
                        )
                    ),
                )
            address = v.ObjectAddress(kind=v.ObjectKind.MESH, id=foreground)
            (front,) = session.query(v.QueryObjects(addresses=(address,))).records(
                v.Mesh
            )
            masked = replace(front, draw_order=999, masks=(mesh,))
            with session.draft("Mask foreground") as draft:
                draft.apply(v.CommandPutMesh(value=masked))
            combined = packet(replace(options, isolate=None))[0]["diagnostics"][
                "pixels"
            ]
            self.assertEqual(combined["front_mesh_id"], foreground)
            self.assertEqual(
                [row["mesh_id"] for row in combined["layers"]], [foreground, mesh]
            )
            self.assertTrue(
                all(
                    120 <= row["contribution_alpha"] <= 135
                    for row in combined["layers"]
                )
            )
            only_fore = replace(
                options, isolate=(v.ObjectTargetMesh(value=foreground),)
            )
            isolated = packet(only_fore)[0]["diagnostics"]
            self.assertEqual(isolated["isolation"]["mask_sources"], [mesh])
            self.assertAlmostEqual(isolated["pixels"]["rgba"][3], 128, delta=1)
            # Off-ROI meshes must not consume a one-pixel probe's render passes.
            distant = replace(geometry, positions=tuple(replace(p, x=p.x + 100) for p in points))
            with session.draft("64 distant triangles") as draft:
                draft.apply(*(v.CommandCreateMesh(spec=v.MeshCreateSpec(
                    id=str(uuid4()), name=f"Distant {i}", geometry=distant, texture_asset_id=blue,
                )) for i in range(64)))
            crowded = packet(replace(options, isolate=None))[0]["diagnostics"]["pixels"]
            self.assertEqual(crowded, combined)
            with session.draft("Invert clipping mask") as draft:
                draft.apply(v.CommandPutMesh(value=replace(masked, inverted_mask=True)))
            self.assertEqual(
                packet(only_fore)[0]["diagnostics"]["pixels"]["rgba"], [0, 0, 0, 0]
            )
            for blend in (v.BlendMode.ADDITIVE, v.BlendMode.MULTIPLICATIVE):
                with session.draft("Blend foreground") as draft:
                    draft.apply(
                        v.CommandPutMesh(value=replace(masked, blend_mode=blend))
                    )
                complex_result = packet(
                    replace(
                        options,
                        isolate=None,
                        pixels=replace(options.pixels, without_mesh=foreground),
                    )
                )[0]["diagnostics"]["pixels"]
                self.assertEqual(
                    complex_result["attribution"], "unsupported_compositing"
                )
                self.assertEqual(complex_result["without_mesh"]["changed_pixels"], 1)
                self.assertGreater(complex_result["without_mesh"]["max_rgba_delta"], 0)
            with session.draft("Cut a transparent hole in the foreground") as draft:
                draft.apply(
                    v.CommandPutMesh(value=masked),
                    v.CommandReplaceImage(
                        id=blue,
                        input=v.ImageInputRgba(
                            width=16,
                            height=16,
                            bytes=tuple(
                                c
                                for y in range(16)
                                for x in range(16)
                                for c in (
                                    0,
                                    0,
                                    255,
                                    0 if 1 <= x <= 5 and 1 <= y <= 14 else 255,
                                )
                            ),
                        ),
                    ),
                )

            def probe(region):
                return packet(
                    v.ObservationDiagnostics(
                        pixels=v.ObservationPixels(region=region, threshold=1),
                    )
                )[0]["diagnostics"]["pixels"]

            for x, front, expected in (
                (3, mesh, [255, 0, 0, 255]),
                (9, foreground, [0, 0, 255, 255]),
            ):
                point = probe((x, 13, x + 1, 14))
                self.assertEqual(point["front_mesh_id"], front)
                self.assertEqual(point["rgba"], expected)
                self.assertEqual(
                    [
                        row["mesh_id"]
                        for row in point["layers"]
                        if row["visible_pixels"]
                    ],
                    [front],
                )
            area = probe((2, 12, 5, 14))
            self.assertEqual(area["total_pixels"], 6)
            front, back = area["layers"]
            self.assertEqual((front["visible_pixels"], front["visible_runs"]), (0, []))
            self.assertEqual(
                (back["visible_pixels"], back["bounds"]), (6, [2, 12, 5, 14])
            )
            self.assertEqual(back["visible_runs"], [[12, 2, 5], [13, 2, 5]])

    def test_path_members_and_physics_follow_replay(self):
        import json
        from zipzi.docs.recipes import read_all

        with self.factory() as runtime, tempfile.TemporaryDirectory() as folder:
            session = runtime.sessions.create()
            path = Path(folder).resolve() / "paths.json"

            def line(y):
                return {
                    "type": "path",
                    "vertexCount": 6,
                    "vertices": [n for x in range(6) for n in (x, y)],
                }

            scene = {
                "skeleton": {"spine": "4.3.26", "images": "."},
                "bones": [
                    {"name": "root"},
                    {"name": "driven", "parent": "root", "length": 1},
                    {"name": "spring", "parent": "driven", "length": 1},
                    {"name": "optional", "parent": "root", "skin": True},
                ],
                "slots": [{"name": "paths", "bone": "root", "attachment": "low"}],
                "skins": [
                    {
                        "name": "default",
                        "attachments": {"paths": {"low": line(0), "high": line(5)}},
                    }
                ],
                "constraints": [
                    {
                        "type": "path",
                        "name": "Follow",
                        "slot": "paths",
                        "bones": ["driven"],
                    },
                    {
                        "type": "physics",
                        "name": "Spring",
                        "bone": "spring",
                        "rotate": 1,
                        "wind": 1,
                    },
                ],
                "animations": {
                    "switch": {
                        "slots": {
                            "paths": {
                                "attachment": [
                                    {"name": "low"},
                                    {"time": 0.5, "name": "high"},
                                    {"time": 1, "name": "high"},
                                ]
                            }
                        }
                    }
                },
            }
            path.write_text(json.dumps(scene), encoding="utf-8")
            with session.import_project(path, v.ImportFormat.SPINE) as job:
                job.wait()
            (clip,) = session.query(
                v.QueryCollection(kind=v.ObjectKind.MOTION, offset=0, limit=2)
            ).records(v.MotionClip)
            joints = session.query(
                v.QueryCollection(kind=v.ObjectKind.BONE, offset=0, limit=8)
            ).records(v.BoneRecord)
            spring = next(b for b in joints if b.bone.name == "spring")
            weights = bind_test_triangle(session, spring)
            selection = v.BoneSelection()

            def sample(pose):
                with session.samples(
                    v.SampleRequest(
                        input=pose,
                        function_target=spring.bone.id,
                        bones=selection,
                        skin_weights=weights,
                        queries=(v.SpatialQueryBoneConstraints(),),
                    )
                ) as job:
                    job.wait()
                    with job.blob() as blob:
                        frames = json.loads(read_all(blob))["frames"]
                for frame in frames:
                    self.assert_bound_vertex_matches_pose(frame, spring.bone.id)
                return frames

            pose = v.SampleInputAnimation(
                times=(0.2, 0.7), motions=((clip.id, 0),), physics=True
            )
            frames = sample(pose)
            solutions = [f["spatial"][0]["value"] for f in frames]
            for frame, rows, y in zip(frames, solutions, (0, 5)):
                path, spring_call = frame["function_trace"]["rig"]["solvers"]
                self.assertEqual(spring_call["applied"], rows[1])
                state, = frame["function_trace"]["states"]
                self.assertEqual(state["slots"], [rows[1]["constraint_id"]])
                self.assertGreater(state["spring"]["integrations"], 0)
                self.assertEqual(path["applied"], rows[0])
                self.assertEqual(len(path["path"]), 6)
                self.assertTrue(all(p[1] == y for p in path["path"]))
            self.assertEqual(
                [[c["kind"] for c in rows] for rows in solutions],
                [["path", "physics"], ["path", "physics"]],
            )
            self.assertNotEqual(
                solutions[0][0]["path_member_id"], solutions[1][0]["path_member_id"]
            )
            self.assertTrue(
                all(
                    not next(b["active"] for b in f["bones"] if b["name"] == "optional")
                    for f in frames
                )
            )
            origins = [
                next(b["world"]["origin"] for b in f["bones"] if b["name"] == "driven")
                for f in frames
            ]
            self.assertAlmostEqual(abs(origins[1][1] - origins[0][1]), 5)
            (replay,) = sample(replace(pose, times=(0.7,)))
            self.assertEqual(replay["bones"], frames[-1]["bones"])
            self.assertEqual(replay["function_trace"]["states"][0]["spring"],
                             frames[-1]["function_trace"]["states"][0]["spring"])
            (disabled,) = sample(replace(pose, times=(0.7,), physics=False))
            self.assertEqual(
                [c["kind"] for c in disabled["spatial"][0]["value"]], ["path"]
            )

            if "gpu_observation" in runtime.capabilities():
                from io import BytesIO
                from PIL import Image
                from zipzi.docs.recipes import observation_packets

                optional = next(b for b in replay["bones"] if b["name"] == "optional")
                layer = v.BoneOverlay(
                    selection=v.BoneSelection(ids=(optional["bone_id"],)),
                    skeleton_only=True,
                )
                from zipzi.inspection import pick_bones, preview_bone_chain
                for include in (False, True):
                    view = v.ObservationView(
                        width=40,
                        height=40,
                        roi=(-2, -2, 2, 2),
                        bones=replace(layer, include_inactive=include, pickable=True),
                    )
                    with session.observe(pose, view) as job:
                        job.wait()
                        with job.blob() as blob:
                            header, png = observation_packets(read_all(blob))[-1]
                    x, y = optional["world"]["origin"]
                    scale = header["view"]["scale"]
                    ox, oy = header["view"]["offset"]
                    hits = pick_bones((header, png), ox + x * scale, oy - y * scale)
                    self.assertEqual([h.bone_id for h in hits], [optional["bone_id"]] if include else [])
                    if hits:
                        single, replay_png = preview_bone_chain(session, (header, png), hits[0].bone_id)
                        self.assertEqual(single["time"], header["time"])
                        self.assertEqual(replay_png, png)
                    with Image.open(BytesIO(png)) as image:
                        cx, cy = round(ox + x * scale), round(oy - y * scale)
                        marker = image.crop((cx - 6, cy - 6, cx + 7, cy + 7))
                        self.assertEqual(marker.getbbox() is not None, include)
                        if include:
                            self.assertTrue(any(r == g == b and a > 80 for r, g, b, a in marker.get_flattened_data()))

                expression = str(uuid4())
                with session.draft("Set playback fades and an expression activation") as draft:
                    draft.apply(
                        v.CommandPutMotion(value=replace(clip, fade_in=0.35, fade_out=0.2)),
                        v.CommandExpression(edit=v.ExpressionEditCreate(id=expression, name="Look")),
                    )
                expressions = ((expression, 0.21),)
                motions = ((clip.id, 0),)
                roi = (-2, -2, 8, 8)
                observed = v.SampleInputAnimation(
                    times=(0.2, 0.45, 0.7), motions=motions,
                    expressions=expressions, physics=True,
                )
                with session.observe(
                    observed, v.ObservationView(width=72, height=72, roi=roi),
                ) as job:
                    job.wait()
                    with job.blob() as blob:
                        expected = observation_packets(read_all(blob))
                render = v.RenderSettings(
                    fps=v.RenderRate(num=4, den=1),
                    range=v.RenderRangeSeconds(start=0.2, end=0.8),
                    size=v.RenderSizePixels(width=72, height=72),
                    framing=v.RenderFramingFixedRoi(rect=roi),
                )
                destination = Path(folder).resolve() / "playback-frames"
                with session.render_frames(
                    destination,
                    v.RenderScenePlayback(motions=motions, expressions=expressions, physics=True),
                    render,
                ) as job:
                    receipt = job.wait()
                self.assertEqual(receipt.plan.time.frame_count, len(expected))
                for index, (_, png) in enumerate(expected):
                    with (
                        Image.open(BytesIO(png)) as baseline,
                        Image.open(destination / f"frame-{index:06d}.png") as exported,
                    ):
                        self.assertEqual(
                            baseline.getchannel("A").tobytes(), exported.getchannel("A").tobytes()
                        )
                        self.assertEqual(
                            [pixel for pixel in baseline.get_flattened_data() if pixel[3] == 255],
                            [pixel for pixel in exported.get_flattened_data() if pixel[3] == 255],
                        )

    def test_deformer_samples_glue_and_nested_offscreen_isolation(self):
        import json
        from zipzi.docs.recipes import create_scene, observation_packets, read_all

        with self.factory() as runtime:
            session = runtime.sessions.create()
            parameter, mesh, _ = create_scene(session)
            _, peer, _ = create_scene(session)
            root, child, outer, inner, warp, bone, glue, pair = (
                str(uuid4()) for _ in range(8)
            )
            (authored,) = session.query(
                v.QueryObjects(
                    addresses=(v.ObjectAddress(kind=v.ObjectKind.MESH, id=mesh),)
                )
            ).records(v.Mesh)
            with session.draft("Nested sleeve and glue") as draft:
                draft.apply(
                    v.CommandCreatePart(
                        value=v.Part(
                            id=root,
                            runtime_id=root,
                            name="Body",
                            parent_id="",
                            enabled=True,
                            draw_order=0,
                        )
                    ),
                    v.CommandCreatePart(
                        value=v.Part(
                            id=child,
                            runtime_id=child,
                            name="Sleeve",
                            parent_id=root,
                            enabled=True,
                            draw_order=0,
                        )
                    ),
                    v.CommandScene(
                        edit=v.SceneEditCreate(
                            id=outer,
                            name="Body buffer",
                            object=v.SceneCreateOffscreen(),
                            part_id=root,
                        )
                    ),
                    v.CommandScene(
                        edit=v.SceneEditCreate(
                            id=inner,
                            name="Sleeve buffer",
                            object=v.SceneCreateOffscreen(),
                            part_id=child,
                        )
                    ),
                    v.CommandScene(
                        edit=v.SceneEditCreate(
                            id=warp,
                            name="Cage",
                            object=v.SceneCreateWarp(bounds=(0, 0, 1, 1)),
                            part_id=child,
                        )
                    ),
                    v.CommandScene(
                        edit=v.SceneEditCreate(
                            id=bone,
                            name="Axes",
                            object=v.SceneCreateBone(),
                            part_id=child,
                        )
                    ),
                    v.CommandPutMesh(
                        value=replace(
                            authored,
                            part_id=child,
                            parent_id=v.SpaceParentIdWarp(value=warp),
                        )
                    ),
                    v.CommandScene(
                        edit=v.SceneEditCreate(
                            id=glue,
                            name="Stitch",
                            object=v.SceneCreateGlue(
                                a=v.SceneReferenceResolved(object_id=mesh),
                                b=v.SceneReferenceResolved(object_id=peer),
                            ),
                        )
                    ),
                    v.CommandSceneContent(
                        edit=v.SceneContentEditInsertGluePair(
                            glue_id=glue,
                            pair=v.GlueVertexPair(
                                id=pair,
                                vertex_a=0,
                                vertex_b=1,
                                weight_a=0.5,
                                weight_b=0.0,
                            ),
                        )
                    ),
                )
            (transform,) = session.query(
                v.QueryObjects(
                    addresses=(v.ObjectAddress(kind=v.ObjectKind.TRANSFORM, id=warp),)
                )
            ).records(v.Transform)
            lattice = transform.warp
            stride = lattice.columns + 1
            binding = str(uuid4())
            with session.draft("Shape and translate the cage") as draft:
                draft.apply(
                    v.CommandCreateBinding(
                        spec=v.MeshBindingCreateSpec(
                            id=binding,
                            mesh_id=mesh,
                            axes=(
                                v.MeshBindingAxisSpec(
                                    parameter_id=parameter, keys=(0, 1)
                                ),
                            ),
                            columns=v.MeshSamples(
                                positions=tuple(
                                    tuple(replace(p, x=p.x + 0.5 * key) for p in authored.base_positions)
                                    for key in (0, 1)
                                ),
                                components=(None,) * 7,
                            ),
                        )
                    ),
                    v.CommandSceneContent(
                        edit=v.SceneContentEditWarpPoints(
                            transform_id=warp,
                            updates=tuple(
                                v.WarpPointPatch(
                                    row=n // stride,
                                    column=n % stride,
                                    point=replace(p, x=p.x + 0.25),
                                )
                                for n, p in enumerate(lattice.points)
                            ),
                        )
                    ),
                )
            pose = v.SampleInputParameters(values=({parameter: 0.5},))
            with session.samples(
                v.SampleRequest(
                    input=pose,
                    skin_weights=v.SampleSkinWeights(
                        mesh_id=mesh, vertex_ids=(0,), trace=True
                    ),
                )
            ) as job:
                job.wait()
                with job.blob() as blob:
                    frame = json.loads(read_all(blob))["frames"][0]
            trace = frame["vertex_trace"]
            (step,) = trace["glue"]
            self.assertEqual(step["glue_id"], glue)
            self.assertEqual(step["pair_id"], pair)
            self.assertEqual(trace["parameters"], {parameter: 0.5})
            self.assertEqual(
                [(k["binding_id"], k["weight"]) for k in trace["keyforms"]],
                [(binding, 0.5), (binding, 0.5)],
            )
            stages = {
                stage["stage"]: stage["positions"][0] for stage in trace["stages"]
            }
            self.assertAlmostEqual(stages["ordinary_keyforms"]["x"], 0.25)
            self.assertAlmostEqual(stages["after_space_parent"]["x"], 0.5)
            self.assertAlmostEqual(step["position"]["x"], 0.75)
            self.assertEqual(
                frame["skin_weights"]["vertices"][0]["position"], step["position"]
            )
            if "gpu_observation" not in runtime.capabilities():
                self.skipTest("CPU-only host")
            options = v.ObservationDiagnostics(
                isolate=(v.ObjectTargetPart(value=child),),
                pixels=v.ObservationPixels(
                    region=(10, 21, 11, 22), threshold=1, without_mesh=mesh
                ),
            )
            view = v.ObservationView(width=32, height=32, roi=(-0.5, -0.5, 1.5, 1.5))

            def render(diag):
                with session.observe(pose, replace(view, diagnostics=diag)) as job:
                    job.wait()
                    with job.blob() as blob:
                        return observation_packets(read_all(blob))[0]

            header, picture = render(options)
            self.assertEqual(header["diagnostics"]["isolation"]["mesh_ids"], [mesh])
            self.assertEqual(
                set(header["diagnostics"]["isolation"]["offscreens"]), {inner, outer}
            )
            self.assertEqual(
                header["diagnostics"]["pixels"]["attribution"],
                "unsupported_compositing",
            )
            controls = {d["id"]: d for d in frame["geometry"]["deformers"]}
            self.assertTrue(controls[warp]["points"])
            pivot, = [b for b in frame["geometry"]["bones"] if b["id"] == bone]
            self.assertTrue(pivot["enabled"])
            self.assertEqual(pivot["x_axis"], [1, 0])

            (peer_record,) = session.query(
                v.QueryObjects(
                    addresses=(v.ObjectAddress(kind=v.ObjectKind.MESH, id=peer),)
                )
            ).records(v.Mesh)
            clip = str(uuid4())
            with session.draft(
                "Animate the sleeve with its stitched neighbor disabled"
            ) as draft:
                draft.apply(
                    v.CommandPutMesh(value=replace(peer_record, enabled=False)),
                    v.CommandMotion(
                        edit=v.MotionEditCreate(
                            id=clip,
                            name="Sleeve",
                            registration_id=str(uuid4()),
                            destination=v.MotionContainerRoot(),
                        )
                    ),
                    v.CommandMotionCurve(
                        clip=clip,
                        edit=v.MotionCurveEditWriteMeshDeformKey(
                            mesh=mesh,
                            vertex_id=2,
                            track_id=str(uuid4()),
                            key_id=str(uuid4()),
                            time=0.1,
                            offset=v.Vec2(x=0, y=0.4),
                        ),
                    ),
                )

            def captured_vertices(pose):
                with session.samples(
                    v.SampleRequest(
                        input=pose,
                        skin_weights=v.SampleSkinWeights(
                            mesh_id=mesh, vertex_ids=(0, 2), trace=True
                        ),
                    )
                ) as job:
                    job.wait()
                    with job.blob() as blob:
                        frame = json.loads(read_all(blob))["frames"][0]
                return frame["skin_weights"]["vertices"], frame["vertex_trace"]["glue"]

            setup, setup_glue = captured_vertices(v.SampleInputParameters(values=({},)))
            replay, replay_glue = captured_vertices(
                v.SampleInputAnimation(times=(0.3,), motions=((clip, 0),))
            )
            self.assertGreater(replay[1]["position"]["y"], setup[1]["position"]["y"])
            self.assertEqual(replay[0]["position"], setup[0]["position"])
            self.assertEqual(replay_glue, setup_glue)

    def test_trace_and_scan_a_midpoint_flip(self):
        import json
        from zipzi.docs.recipes import create_scene, read_all
        from zipzi.inspection import scan_interval, geometry_samples, compare_geometry

        with self.factory() as runtime:
            session = runtime.sessions.create()
            parameter, mesh, _ = create_scene(session)
            at = lambda x: v.SampleInputParameters(values=({parameter: x},))
            base = (v.Vec2(x=0, y=0), v.Vec2(x=1, y=0), v.Vec2(x=0, y=1))
            flipped = (*base[:2], v.Vec2(x=0, y=-1))
            binding = str(uuid4())
            with session.draft("Fold and unfold") as draft:
                draft.apply(
                    v.CommandCreateBinding(
                        spec=v.MeshBindingCreateSpec(
                            id=binding,
                            mesh_id=mesh,
                            axes=(
                                v.MeshBindingAxisSpec(
                                    parameter_id=parameter, keys=(0, 1, 2)
                                ),
                            ),
                            columns=v.MeshSamples(
                                positions=(base, flipped, base), components=(None,) * 7,
                            ),
                        )
                    )
                )
            report = scan_interval(
                session,
                at,
                0,
                2,
                budget=3,
                track_vertices=v.SampleSkinWeights(mesh_id=mesh, vertex_ids=(2,)),
                max_deviation=1,
            )
            self.assertEqual(report["stop_reason"], "budget")
            self.assertEqual(report["worst"]["position"], 1)
            self.assertIn("flipped", report["worst"]["triggers"])
            reference, current = geometry_samples(
                session,
                v.SampleInputParameters(values=({parameter: 0.25}, {parameter: 1})),
            )
            metrics = compare_geometry(reference, current)["meshes"][mesh]
            self.assertEqual(reference["parameters"][parameter], 0.25)
            self.assertEqual(metrics["displacement"][2], (0, -1.5))
            (triangle,) = metrics["triangles"]
            self.assertEqual(triangle["relative_area"], -2)
            self.assertTrue(triangle["flipped"])
            self.assertEqual(triangle["edge_ratios"][2], 2)
            self.assertEqual(report["worst"]["metrics"]["midpoint_deviation"], 2)
            self.assertEqual(report["unresolved"], [(0, 1), (1, 2)])
            request = v.SampleRequest(
                input=at(0.5),
                skin_weights=v.SampleSkinWeights(
                    mesh_id=mesh, vertex_ids=(2,), trace=True
                ),
            )
            with session.samples(request) as job:
                job.wait()
                with job.blob() as blob:
                    frame = json.loads(read_all(blob))["frames"][0]
            self.assertEqual(frame["skin_weights"]["binding"], "unweighted")
            self.assertEqual(frame["vertex_trace"]["parameters"], {parameter: 0.5})
            keys = frame["vertex_trace"]["keyforms"]
            self.assertEqual([k["weight"] for k in keys], [0.5, 0.5])
            self.assertTrue(
                all(
                    k["binding_id"] == binding and len(k["sample_ids"]) == 1
                    for k in keys
                )
            )
            self.assertEqual(
                frame["skin_weights"]["vertices"][0]["position"], {"x": 0, "y": 0}
            )

    def test_framing_tracks_a_masked_part_through_missing_frames(self):
        from io import BytesIO
        from PIL import Image
        from zipzi.docs.recipes import create_scene
        from zipzi.inspection import observe_framed

        with self.factory() as runtime:
            if "gpu_observation" not in runtime.capabilities():
                self.skipTest("CPU-only host")
            session = runtime.sessions.create()
            param, sleeve, asset = create_scene(session)
            _, neighbor, _ = create_scene(session)
            part, mask = str(uuid4()), str(uuid4())
            (mesh,) = session.query(
                v.QueryObjects(
                    addresses=(v.ObjectAddress(kind=v.ObjectKind.MESH, id=sleeve),)
                )
            ).records(v.Mesh)
            strip = tuple(
                v.Vec2(x=x, y=y) for x, y in ((0, 0), (3, 0), (3, 0.5), (0, 0.5))
            )
            with session.draft("Mask and move the sleeve") as draft:
                draft.apply(
                    v.CommandCreatePart(
                        value=v.Part(
                            id=part,
                            runtime_id=part,
                            name="Sleeve",
                            parent_id="",
                            enabled=True,
                            draw_order=0,
                        )
                    ),
                    v.CommandCreateMesh(
                        spec=v.MeshCreateSpec(
                            id=mask,
                            name="Clip",
                            texture_asset_id=asset,
                            geometry=v.MeshGeometry(
                                vertex_ids=(0, 1, 2, 3),
                                positions=strip,
                                uvs=strip,
                                triangles=((0, 1, 2), (0, 2, 3)),
                            ),
                        )
                    ),
                    v.CommandPutMesh(value=replace(mesh, part_id=part, masks=(mask,))),
                    v.CommandCreateBinding(
                        spec=v.MeshBindingCreateSpec(
                            id=str(uuid4()),
                            mesh_id=sleeve,
                            axes=(
                                v.MeshBindingAxisSpec(
                                    parameter_id=param, keys=(-1, 0, 1)
                                ),
                            ),
                            columns=v.MeshSamples(
                                positions=tuple(
                                    tuple(replace(p, x=p.x + shift) for p in mesh.base_positions)
                                    for shift in (0, 0, 2)
                                ),
                                components=((0., 1., 1.),) + (None,) * 6,
                            ),
                        )
                    ),
                )
            selection = (v.ObjectTargetPart(value=part),)
            query = v.SpatialQueryBounds(targets=selection)
            view = v.ObservationView(
                width=96,
                height=32,
                roi=(0, 0, 3, 1),
                diagnostics=v.ObservationDiagnostics(isolate=selection),
            )
            pose = v.SampleInputParameters(
                values=tuple({param: x} for x in (-1, -1, 0, 1, -1))
            )
            for visible in (None, (0, 0, 96, 32)):
                fixed = list(
                    observe_framed(session, pose, view, query, visible_region=visible)
                )
                mappings = [packet[0]["view"] for _, packet in fixed]
                self.assertTrue(all(m == mappings[0] for m in mappings))
                for i in (2, 3):
                    header, png = fixed[i][1]
                    deps = header["diagnostics"]["isolation"]
                    self.assertEqual(deps["mesh_ids"], [sleeve])
                    self.assertEqual(deps["mask_sources"], [mask])
                    self.assertNotIn(neighbor, deps["mesh_ids"])
                    ox, oy = header["view"]["offset"]
                    scale = header["view"]["scale"]
                    with Image.open(BytesIO(png)) as image:

                        def alpha(x, y):
                            return image.getpixel(
                                (int(ox + scale * x), int(oy - scale * y))
                            )[3]

                        shift = (i - 2) * 2
                        self.assertEqual(alpha(shift + 0.1, 0.25), 255)
                        self.assertEqual(alpha(2.1 - shift, 0.25), 0)
                        if visible is None:
                            self.assertEqual(alpha(shift + 0.1, 0.75), 0)
                follow = list(
                    observe_framed(
                        session,
                        pose,
                        view,
                        query,
                        follow=True,
                        fallback=view.roi,
                        visible_region=visible,
                    )
                )
                self.assertEqual(
                    [s["status"] for s, _ in follow],
                    ["fallback", "fallback", "follow", "follow", "previous"],
                )
                self.assertEqual(follow[0][1][0]["view"], follow[1][1][0]["view"])
                self.assertEqual(follow[3][1][0]["view"], follow[4][1][0]["view"])
                self.assertNotEqual(follow[2][1][0]["view"], follow[3][1][0]["view"])
                for i in (2, 3):
                    bounds = follow[i][0]["bounds"]
                    self.assertAlmostEqual(bounds[0], (i - 2) * 2, delta=1 / 32)
                    self.assertAlmostEqual(
                        bounds[3], 0.5 if visible else 1.0, delta=1 / 32
                    )
                frames = list(
                    observe_framed(
                        session,
                        replace(pose, values=pose.values[:2]),
                        view,
                        query,
                        follow=True,
                        visible_region=visible,
                    )
                )
                reason = "no_visible_pixels_in_region" if visible else "filtered_out"
                self.assertTrue(
                    all(
                        s["empty_reason"] == reason
                        and s["status"] == "empty"
                        and packet is None
                        for s, packet in frames
                    )
                )

    def test_registered_rectangles_and_replaced_vertex(self):
        from io import BytesIO
        from PIL import Image, ImageDraw
        from zipzi.docs.recipes import create_scene
        from zipzi.inspection import (
            compare_packets,
            geometry_samples,
            compare_geometry,
        )

        size = (12, 8)

        def packet(time, value):
            picture = Image.new("RGBA", size)
            ImageDraw.Draw(picture).rectangle((3, 2, 8, 4), fill=(value, 0, 0, 255))
            stream = BytesIO()
            picture.save(stream, format="PNG")
            return dict(
                time=time,
                width=12,
                height=8,
                alpha_mode="straight",
                view=dict(roi=[0, 0, 12, 8], scale=1, offset=[0, 8]),
            ), stream.getvalue()

        reference, current = packet(1, 40), packet(2, 140)
        report = compare_packets(
            reference, current, visible_runs=[(y, 3, 5) for y in range(2, 5)]
        )
        self.assertEqual(report["changed"], {"count": 18, "bounds": (3, 2, 9, 5)})
        self.assertEqual(report["inside"]["count"], 6)
        self.assertEqual(report["outside"]["count"], 12)
        self.assertEqual(report["alpha"]["count"], 0)
        self.assertEqual(report["color"]["count"], 18)
        self.assertTrue({"side_by_side", "heatmap", "onion"}.isdisjoint(report))
        self.assertEqual(
            compare_packets(current, current)["changed"], {"count": 0, "bounds": None}
        )
        shifted = dict(current[0], view=dict(current[0]["view"], offset=[1, 8]))
        self.assertEqual(
            compare_packets(reference, (shifted, current[1]))["reasons"],
            ["view_mismatch"],
        )
        with self.factory() as runtime:
            session = runtime.sessions.create()
            _, mesh, _ = create_scene(session)
            pose = v.SampleInputParameters(values=({},))
            (ref,) = geometry_samples(session, pose)
            (authored,) = session.query(
                v.QueryObjects(
                    addresses=(v.ObjectAddress(kind=v.ObjectKind.MESH, id=mesh),)
                )
            ).records(v.Mesh)
            with session.draft("Replace a stable vertex") as draft:
                draft.apply(
                    v.CommandPutMesh(
                        value=replace(
                            authored, vertex_ids=(0, 1, 9), triangles=((0, 1, 9),)
                        )
                    )
                )
            (after,) = geometry_samples(session, pose)
            delta = compare_geometry(ref, after)["meshes"][mesh]
            self.assertEqual(delta["status"], "topology_changed")
            self.assertEqual(
                (delta["removed_vertices"], delta["added_vertices"]), ([2], [9])
            )
            self.assertEqual(
                (delta["removed_triangles"], delta["added_triangles"]),
                ([(0, 1, 2)], [(0, 1, 9)]),
            )

    def test_motion_interval_finds_the_flip_and_reports_unchecked_spans(self):
        from zipzi.docs.recipes import create_scene, observation_packets, read_all
        from zipzi.inspection import (
            scan_interval,
            compare_packets,
            geometry_samples,
            compare_geometry,
        )

        with self.factory() as runtime:
            session = runtime.sessions.create()
            _, mesh, _ = create_scene(session)
            clip, track = str(uuid4()), str(uuid4())
            with session.draft("Fold the triangle at half a second") as draft:
                draft.apply(
                    v.CommandMotion(
                        edit=v.MotionEditCreate(
                            id=clip,
                            name="Fold",
                            registration_id=str(uuid4()),
                            destination=v.MotionContainerRoot(),
                        )
                    )
                )
                for t, y in ((0, 0), (0.5, -2), (1, 0)):
                    draft.apply(
                        v.CommandMotionCurve(
                            clip=clip,
                            edit=v.MotionCurveEditWriteMeshDeformKey(
                                mesh=mesh,
                                vertex_id=2,
                                track_id=track,
                                key_id=str(uuid4()),
                                time=t,
                                offset=v.Vec2(x=0, y=y),
                            ),
                        )
                    )
            (motion,) = session.query(
                v.QueryObjects(
                    addresses=(v.ObjectAddress(kind=v.ObjectKind.MOTION, id=clip),)
                )
            ).records(v.MotionClip)
            with session.draft("Play once without fades") as draft:
                draft.apply(
                    v.CommandPutMotion(
                        value=replace(
                            motion, duration=1.1, fade_in=0, fade_out=0, looping=False
                        )
                    )
                )
            # The clip activates at the first 60 Hz update.
            start = 1 / 60
            end = start + 1
            middle = start + 0.5
            source = session.source

            def at(t):
                return v.SampleInputAnimation(times=(t,), motions=((clip, 0),))

            report = scan_interval(
                session,
                at,
                start,
                end,
                budget=3,
                track_vertices=v.SampleSkinWeights(mesh_id=mesh, vertex_ids=(2,)),
            )
            self.assertEqual(report["stop_reason"], "budget")
            self.assertAlmostEqual(report["worst"]["position"], middle)
            self.assertEqual(
                [s["metrics"]["flipped"] for s in report["samples"]], [0, 1, 0]
            )
            self.assertAlmostEqual(
                report["worst"]["metrics"]["midpoint_deviation"], 2, places=4
            )
            mid = report["worst"]["position"]
            self.assertEqual(report["unresolved"], [(start, mid), (mid, end)])
            self.assertTrue(
                all(r["stop_reason"] == "budget" for r in report["intervals"])
            )
            ref, cur = geometry_samples(session, replace(at(mid), times=(start, mid)))
            compared = compare_geometry(ref, cur)
            self.assertAlmostEqual(compared["current"]["time"], mid)
            self.assertTrue(compared["meshes"][mesh]["triangles"][0]["flipped"])

            known = start + 0.25
            seeded = scan_interval(session, at, start, end, known=(known,), budget=7)
            midpoints = [
                (a + b) / 2 for a, b in ((start, known), (known, mid), (mid, end))
            ]
            actual = [s["position"] for s in seeded["samples"]]
            for point in (known, mid, *midpoints):
                self.assertTrue(any(abs(p - point) < 1e-7 for p in actual))
            coverage = seeded["intervals"]
            self.assertEqual((coverage[0]["start"], coverage[-1]["end"]), (start, end))
            self.assertTrue(
                all(a["end"] == b["start"] for a, b in zip(coverage, coverage[1:]))
            )
            short = scan_interval(session, at, start, end, known=(known,), budget=2)
            self.assertEqual(short["unvisited_known"], [known])
            self.assertEqual(short["unresolved"], [(start, known), (known, end)])

            coarse = scan_interval(session, at, start, end, min_step=2)
            self.assertEqual(coarse["stop_reason"], "min_step")
            self.assertEqual(
                coarse["intervals"],
                [dict(start=start, end=end, stop_reason="min_step")],
            )
            interrupted = False

            def interrupt_after_pose(t):
                nonlocal interrupted
                interrupted = True
                return at(t)

            partial = scan_interval(
                session,
                interrupt_after_pose,
                start,
                end,
                cancelled=lambda: interrupted,
                image_metric=lambda *_: self.fail("Unexpected render"),
            )
            self.assertEqual(partial["stop_reason"], "cancelled")
            self.assertEqual(partial["unresolved"], [(start, end)])
            self.assertTrue(partial["samples"][0]["image_metric_pending"])
            if "gpu_observation" not in runtime.capabilities():
                self.skipTest("CPU-only host")
            view = v.ObservationView(width=24, height=24, roi=(-1, -1, 2, 2))

            def render(host, pose, frozen):
                with host.observe(pose, view, source=frozen) as job:
                    job.wait()
                    with job.blob() as blob:
                        return observation_packets(read_all(blob))[0]

            baseline = render(session, at(start), source)
            observed = []

            def metric(host, pose, frozen):
                packet = render(host, pose, frozen)
                observed.append(packet[0]["time"])
                self.assertAlmostEqual(observed[-1], pose.times[0])
                self.assertEqual(packet[0]["source"], source.to_wire())
                return compare_packets(baseline, packet)["changed"]["count"] / 10

            image_scan = scan_interval(
                session,
                at,
                start,
                end,
                budget=8,
                image_metric=metric,
                cancelled=lambda: len(observed) >= 3,
            )
            self.assertEqual(image_scan["stop_reason"], "cancelled")
            self.assertIn("image", image_scan["worst"]["triggers"])
            self.assertEqual(len(observed), 3)
            self.assertEqual(image_scan["unresolved"], [(start, mid), (mid, end)])
