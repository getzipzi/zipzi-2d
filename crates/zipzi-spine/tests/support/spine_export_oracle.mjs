// Compare the same animation in the official runtime before and after Zipzi export.
import assert from "node:assert/strict";
import fs from "node:fs";
import { loadRuntime } from "./spine_runtime.mjs";

const [source, exported, scratch, mode] = process.argv.slice(2);
const api = await loadRuntime(scratch);
function load(stem) {
    const atlas = new api.TextureAtlas(fs.readFileSync(stem + ".atlas", "utf8"));
    const data = new api.SkeletonJson(new api.AtlasAttachmentLoader(atlas))
        .readSkeletonData(JSON.parse(fs.readFileSync(stem + ".json", "utf8")));
    const state = new api.AnimationState(new api.AnimationStateData(data));
    const events = [];
    state.addListener({event: (_, event) => events.push([event.time,event.data.name,event.intValue,event.floatValue,event.stringValue])});
    return { data, skeleton: new api.Skeleton(data), state, events };
}
function sample(actor) {
    const {skeleton} = actor;
    const bones = Object.fromEntries(skeleton.bones.map(b => {
        const {worldX, worldY, a, b: yx, c, d} = b.appliedPose;
        return [b.data.name, [worldX,worldY,a,yx,c,d]];
    }));
    const slots = skeleton.drawOrder.appliedPose.map(slot => {
        const {attachment, color} = slot.appliedPose;
        const xy = [];
        if (attachment instanceof api.MeshAttachment) {
            attachment.computeWorldVertices(skeleton, slot, 0, attachment.worldVerticesLength, xy, 0, 2);
        } else if (attachment instanceof api.RegionAttachment) {
            attachment.computeWorldVertices(slot, attachment.getOffsets(slot.appliedPose), xy, 0, 2);
        }
        const vertices = [];
        const uv = xy.length ? attachment.sequence.getUVs(0) : [];
        for (let i = 0; i < xy.length; i += 2) vertices.push([uv[i], uv[i+1], xy[i], xy[i+1]]);
        vertices.sort((a,b) => a[0]-b[0] || a[1]-b[1]);
        const control = [];
        if (attachment instanceof api.PointAttachment) {
            const pose = slot.bone.appliedPose;
            const pt = attachment.computeWorldPosition(pose, {x:0,y:0});
            control.push(pt.x,pt.y,attachment.computeWorldRotation(pose));
        } else if (attachment instanceof api.PathAttachment || attachment instanceof api.BoundingBoxAttachment) {
            attachment.computeWorldVertices(skeleton,slot,0,attachment.worldVerticesLength,control,0,2);
        }
        return {control,name:slot.data.name, attachment:attachment?.name, tint:[color.r,color.g,color.b,color.a], vertices};
    });
    return {bones, slots, events:actor.events};
}
function compare(a,b,label) {
    if (typeof a === "number") {
        assert.ok(Math.abs(a-b) <= 2e-4, `${label}: ${a} != ${b}`);
    } else if (a && typeof a === "object") {
        assert.deepEqual(Object.keys(a).sort(),Object.keys(b).sort(),label);
        for (const k of Object.keys(a)) compare(a[k],b[k],label + "/" + k);
    } else assert.equal(b,a,label);
}
function compareSpineSources() {
    const actors = [load(source),load(exported)];
    for (const actor of actors) actor.skeleton.updateWorldTransform(api.Physics.pose);
    compare(sample(actors[0]),sample(actors[1]),"setup");
    assert.equal(actors[0].data.animations[0].duration,actors[1].data.animations[0].duration);
    for (const actor of actors) actor.state.setAnimation(0, "move", false);
    for (let frame = 0; frame <= 60; frame++) {
        for (const {skeleton,state} of actors) {
            if (frame === 20 || frame === 40) {
                skeleton.setSkin(frame === 20 ? "alternate" : "default");
                skeleton.setupPoseSlots();
            }
            const dt = frame ? 1/60 : 0;
            skeleton.update(dt);
            state.update(dt);
            state.apply(skeleton);
            skeleton.updateWorldTransform(api.Physics.update);
        }
        compare(sample(actors[0]),sample(actors[1]),"frame " + frame);
    }

    assert.equal(actors[0].events.length,2);
}

function compareNativeFrames() {
    const reference = JSON.parse(fs.readFileSync(source, "utf8"));
    const actor = load(exported);
    const {skeleton, state, data} = actor;
    compare(reference.duration, data.findAnimation(reference.clip).duration, "playback period");
    let elapsed = 0;
    for (const frame of reference.frames) {
        if (frame.time === null) {
            skeleton.updateWorldTransform(api.Physics.pose);
        } else {
            if (frame.time === 0) state.setAnimation(0, reference.clip, reference.loop);
            const dt = frame.time - elapsed;
            skeleton.update(dt);
            state.update(dt);
            state.apply(skeleton);
            skeleton.updateWorldTransform(api.Physics.update);
            elapsed = frame.time;
        }
        const slots = sample(actor).slots.filter(slot => slot.attachment !== undefined)
            .map(({attachment, vertices}) => ({attachment, vertices}));
        compare(frame.slots, slots, frame.time === null ? "setup" : `t=${frame.time}`);
    }
}

if (mode === "--native-frames") compareNativeFrames();
else if (mode === "--islands") {
    const actors = [load(source), load(exported)];
    for (const actor of actors) actor.state.setAnimation(0, "move", true);
    for (let frame = 0; frame <= 90; frame++) {
        const poses = actors.map(({ state, skeleton }) => {
            if (frame === 0 || frame === 12 || frame === 60) {
                skeleton.setSkin(frame === 12 ? "alternate" : "pair");
                if (frame === 0) skeleton.setupPoseSlots();
            }
            const dt = frame ? 1 / 60 : 0;
            skeleton.update(dt);
            state.update(dt);
            state.apply(skeleton);
            skeleton.updateWorldTransform(api.Physics.update);
            return sample({skeleton}).slots.flatMap(slot => slot.vertices)
                .sort((a,b) => a[0]-b[0] || a[1]-b[1]);
        });
        compare(poses[0], poses[1], "split vertices frame " + frame);
    }
} else compareSpineSources();
