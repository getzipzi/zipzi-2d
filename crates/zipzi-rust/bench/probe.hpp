#pragma once
// Driver for an external checkout of spine-cpp 4.3. No GPU or texture decoding.
#include <spine/spine.h>
#include <spine/SkeletonRenderer.h>
#include <algorithm>
#include <chrono>
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <memory>
#include <vector>

using namespace spine;
namespace spine {
SpineExtension *getDefaultExtension() { return new DefaultSpineExtension(); }
}

// Distinct handles preserve atlas page boundaries in SkeletonRenderer batches.
struct Pages : TextureLoader {
    void load(AtlasPage &page, const String &) override { page.texture = new int(1); }
    void unload(void *texture) override { delete static_cast<int *>(texture); }
};

// A second, deliberately lean baseline for geometry generation only.
// Ignore clipping. The harness also checks XY against the renderer for every frame.
static size_t positionsOnly(Skeleton &sk, std::vector<float> &buffer) {
    auto &order = sk.getDrawOrder().getAppliedPose();
    size_t end = 0;
    for (size_t i = 0; i < order.size(); ++i) {
        Slot &slot = *order[i];
        auto &pose = slot.getAppliedPose();
        auto *item = pose.getAttachment();
        if (!item || !slot.getBone().isActive() || pose.getColor().a == 0) continue;
        const auto &type = item->getRTTI();
        if (type.isExactly(MeshAttachment::rtti)) {
            auto &mesh = *static_cast<MeshAttachment *>(item);
            if (mesh.getColor().a == 0) continue;
            const size_t count = mesh.getWorldVerticesLength();
            if (buffer.size() < end + count) buffer.resize(end + count);
            mesh.computeWorldVertices(sk, slot, 0, count, buffer.data() + end, 0, 2);
            end += count;
        } else if (type.isExactly(RegionAttachment::rtti)) {
            auto &region = *static_cast<RegionAttachment *>(item);
            if (region.getColor().a == 0) continue;
            if (buffer.size() < end + 8) buffer.resize(end + 8);
            region.computeWorldVertices(slot, region.getOffsets(pose).buffer(), buffer.data() + end, 0);
            end += 8;
        }
    }
    return end;
}
