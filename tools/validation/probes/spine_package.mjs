// Exercise the actual delivered JSON and atlas with the repository's Spine 4.3 runtime.
import fs from "node:fs";
import { pathToFileURL } from "node:url";
import { loadRuntime } from "../../../crates/zipzi-spine/tests/support/spine_runtime.mjs";

const [file, scratch, runtime42] = process.argv.slice(2);
const source = JSON.parse(fs.readFileSync(file, "utf8"));
const legacy = source.skeleton.spine.startsWith("4.2.");
if (legacy && !runtime42) throw Error("Supply the official 4.2 spine-core.mjs using --runtime-42");
if (!legacy && !source.skeleton.spine.startsWith("4.3.")) throw Error("Unsupported runtime version");
const api = legacy ? await import(pathToFileURL(runtime42)) : await loadRuntime(scratch);
const atlas = new api.TextureAtlas(fs.readFileSync(file.replace(/\.json$/, ".atlas"), "utf8"));
const data = new api.SkeletonJson(new api.AtlasAttachmentLoader(atlas)).readSkeletonData(source);
const skins = data.skins.length ? data.skins : [null];
for (const skin of skins) {
    for (const animation of [null, ...data.animations]) {
        const skeleton = new api.Skeleton(data);
        if (skin) {
            skeleton.setSkin(skin);
            if (legacy) skeleton.setSlotsToSetupPose();
            else skeleton.setupPoseSlots();
        }
        const state = new api.AnimationState(new api.AnimationStateData(data));
        if (animation) state.setAnimation(0, animation.name, true);
        for (const dt of animation ? [0, animation.duration / 2, animation.duration / 2, 1 / 60] : [0]) {
            skeleton.update(dt);
            state.update(dt);
            state.apply(skeleton);
            skeleton.updateWorldTransform(api.Physics.update);
            for (const slot of legacy ? skeleton.drawOrder : skeleton.drawOrder.appliedPose) {
                const mesh = legacy ? slot.getAttachment() : slot.appliedPose.attachment;
                if (mesh instanceof api.MeshAttachment) {
                    const xy = [];
                    if (legacy) mesh.computeWorldVertices(slot, 0, mesh.worldVerticesLength, xy, 0, 2);
                    else mesh.computeWorldVertices(skeleton, slot, 0, mesh.worldVerticesLength, xy, 0, 2);
                    if (!xy.every(Number.isFinite)) {
                        throw Error(`Invalid vertex in ${skin?.name ?? "default"}/${animation?.name ?? "setup"}`);
                    }
                }
            }
        }
    }
}
console.log(JSON.stringify({
    pages: atlas.pages.map(p => p.name),
    clips: data.animations.map(a => a.name),
    skins: data.skins.map(s => s.name),
}));
