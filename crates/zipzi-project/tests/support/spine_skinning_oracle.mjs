// Local acceptance oracle. Run through the ignored spine_skinning tests with Node 24+.
import fs from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";
import { stripTypeScriptTypes } from "node:module";

const [sourceFile, atlasFile, clip, timesJSON, outputDir] = process.argv.slice(2);
const runtime = path.resolve("third_party/spine-runtimes/spine-ts/spine-core/src");
const compiled = path.join(outputDir, "spine-ts");
fs.mkdirSync(compiled);
fs.writeFileSync(path.join(compiled, "package.json"), '{"type":"module"}');
for (const file of fs.readdirSync(runtime, { recursive: true }).filter(f => f.endsWith(".ts"))) {
    const output = path.join(compiled, file.replace(/\.ts$/, ".js"));
    fs.mkdirSync(path.dirname(output), { recursive: true });
    fs.writeFileSync(output, stripTypeScriptTypes(fs.readFileSync(path.join(runtime, file), "utf8"), { mode: "transform" }));
}
const api = await import(pathToFileURL(path.join(compiled, "index.js")));
const atlas = new api.TextureAtlas(fs.readFileSync(atlasFile, "utf8"));
const data = new api.SkeletonJson(new api.AtlasAttachmentLoader(atlas)).readSkeletonData(JSON.parse(fs.readFileSync(sourceFile, "utf8")));
const skeleton = new api.Skeleton(data);
const state = new api.AnimationState(new api.AnimationStateData(data));
const regions = {};
for (const r of atlas.regions) {
    const turn = r.degrees / 90;
    if (![0, 1, 2, 3].includes(turn)) throw Error("Unexpected atlas packing angle");
    const right = (r.x + (turn % 2 ? r.height : r.width)) / r.page.width;
    const bottom = (r.y + (turn % 2 ? r.width : r.height)) / r.page.height;
    const corners = [[r.u,bottom],[right,bottom],[right,r.v],[r.u,r.v]];
    regions[r.name] = {
        trim: [r.offsetX / r.originalWidth, r.offsetY / r.originalHeight,
               (r.offsetX + r.width) / r.originalWidth, (r.offsetY + r.height) / r.originalHeight],
        uv: corners.map((_, i) => {
            const [x,y] = corners[(i + turn) % 4];
            return [x, 1-y];
        }),
    };
}

function capture(label) {
    // Meshes sharing a slot are observed in separate batches, including hidden setup attachments.
    const batches = [], perSlot = new Map();
    for (const {slotIndex, placeholder, attachment} of data.defaultSkin.getAttachments()) {
        if (!(attachment instanceof api.MeshAttachment)) continue;
        const slot = skeleton.slots[slotIndex];
        const pose = slot.appliedPose;
        // For the unmodified weights clip every mesh occupies its original slot.
        // Character alternatives have no deform tracks in the FK projection.
        if (pose.deform.length && (pose.attachment !== attachment ||
            pose.deform.some((v, i) => v !== (attachment.bones ? 0 : attachment.vertices[i])))) {
            throw Error("Non-neutral deform in a skinning-only reference");
        }
        const xy = [];
        attachment.computeWorldVertices(skeleton, slot, 0, attachment.worldVerticesLength, xy, 0, 2);
        const uv = Array.from(attachment.sequence.getUVs(0), (v, i) => i % 2 ? 1 - v : v);
        const batch = perSlot.get(slotIndex) ?? 0;
        perSlot.set(slotIndex, batch + 1);
        (batches[batch] ??= []).push({slot: slot.data.name, placeholder, weighted: !!attachment.bones,
            xy, uv, indices: Array.from(attachment.triangles)});
    }
    const locals = skeleton.bones.map(b => {
        const {x,y,rotation,scaleX,scaleY,shearX,shearY} = b.pose;
        return [x,y,rotation,scaleX,scaleY,shearX,shearY];
    });
    return { label, locals, batches };
}
skeleton.updateWorldTransform(api.Physics.none);
const frames = [capture("setup")];
state.setAnimation(0, clip, false);
let last = 0;
for (const time of JSON.parse(timesJSON)) {
    do {
        const next = Math.min(time, last + 1/60);
        const dt = Math.fround(next - last);
        skeleton.update(dt);
        state.update(dt);
        state.apply(skeleton);
        skeleton.updateWorldTransform(api.Physics.none);
        last = next;
    } while (last < time);
    frames.push(capture(clip + "@" + time));
}
fs.writeFileSync(path.join(outputDir, "reference.json"), JSON.stringify({ regions, frames }));
