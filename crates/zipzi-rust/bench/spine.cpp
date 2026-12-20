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

int main(int argc, char **argv) {
    if (argc != 5 && argc != 6) return 1;
    const bool xy = argc == 6;
    std::vector<float> buffer;
    size_t used = 0;
    Bone::setYDown(false);
    Pages pages;
    Atlas atlas(argv[2], &pages);
    SkeletonJson loader(atlas);
    std::unique_ptr<SkeletonData> data(loader.readSkeletonDataFile(argv[1]));
    if (!data) {
        fprintf(stderr, "%s\n", loader.getError().buffer());
        return 1;
    }
    Animation *anim = data->findAnimation(argv[3]);
    if (!anim) return 2;
    const int frames = std::min(60, int(ceilf(anim->getDuration() * 60.f)) - 1);
    const int count = atoi(argv[4]);
    if (frames <= 3 || count < 0) return 3;
    AnimationStateData settings(*data);
    SkeletonRenderer renderer;
    std::vector<double> samples;
    samples.reserve(count);
    for (int i = 0; i < (count ? count + 12 : 1); ++i) {
        Skeleton sk(*data);
        AnimationState state(settings);
        state.setAnimation(0, *anim, false);
        auto tick = [&](float dt) -> RenderCommand * {
            state.update(dt);
            state.apply(sk);
            sk.update(dt);
            sk.updateWorldTransform(Physics_Update);
            if (!xy) return renderer.render(sk);
            used = positionsOnly(sk, buffer);
            return nullptr;
        };
        tick(0);
        if (!count) printf("%d %.9g %zu\n", frames, anim->getDuration(), sk.getBones().size());
        const auto start = std::chrono::steady_clock::now();
        for (int k = 0; k < frames; ++k) {
            RenderCommand *cmd = tick(1.f / 60.f);
            if (!count) {
                for (size_t j = 0; j < used; ++j) printf("%.9g ", buffer[j]);
                for (; cmd; cmd = cmd->next) {
                    for (int j = 0; j < 2 * cmd->numVertices; ++j)
                        printf("%.9g ", cmd->positions[j]);
                }
                printf("\n");
            }
        }
        const auto elapsed = std::chrono::steady_clock::now() - start;
        if (i >= 12)
            samples.push_back(std::chrono::duration<double, std::nano>(elapsed).count() / frames);
    }
    if (count) {
        std::sort(samples.begin(), samples.end());
        printf("%d %.5f %.5f\n", frames, samples[count / 2], samples[95 * count / 100]);
    }
}
