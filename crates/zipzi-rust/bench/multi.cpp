// Linked only by multi.py. The Rust timing driver uses the same clock,
// frame barriers and worker count for the C++ and Rust implementations.
#include "probe.hpp"
#include <cstring>

struct Source {
    Pages pages;
    Atlas atlas;
    std::unique_ptr<SkeletonData> data;
    Animation *clip;
    std::unique_ptr<AnimationStateData> settings;

    Source(const char *json, const char *path, const char *motion) : atlas(path, &pages) {
        SkeletonJson loader(atlas);
        data.reset(loader.readSkeletonDataFile(json));
        if (!data) {
            fprintf(stderr, "%s\n", loader.getError().buffer());
            std::exit(1);
        }
        clip = data->findAnimation(motion);
        if (!clip) std::exit(2);
        settings.reset(new AnimationStateData(*data));
    }
};

enum Mode { Commands, Positions, Direct };

// Retain one independent output per actor. In particular, a subsequent render
// cannot invalidate the previous actor's RenderCommand chain.
struct Actor {
    Skeleton sk;
    AnimationState state;
    Animation &clip;
    std::unique_ptr<SkeletonRenderer> renderer;
    RenderCommand *commands = nullptr;
    std::vector<float> xy;
    size_t used = 0;
    float clock;
    float last = -1;

    Actor(Source &s, Mode mode, float phase)
        : sk(*s.data), state(*s.settings), clip(*s.clip), clock(phase) {
        if (mode == Commands) renderer.reset(new SkeletonRenderer());
        if (mode != Direct) state.setAnimation(0, clip, true).setTrackTime(phase);
        tick(mode, 0);
    }

    void tick(Mode mode, float dt) {
        if (mode == Direct) {
            clock += dt;
            float time = std::fmod(clock, clip.getDuration());
            clip.apply(sk, last, time, false, nullptr, 1.f, MixFrom_Setup, false, false, false);
            last = time;
        } else {
            state.update(dt);
            state.apply(sk);
        }
        sk.update(dt);
        sk.updateWorldTransform(Physics_Update);
        if (mode == Commands) commands = renderer->render(sk);
        else used = positionsOnly(sk, xy);
    }
};

struct Group {
    Mode mode;
    std::vector<std::unique_ptr<Actor>> actors;
};

extern "C" {
Source *multi_source(const char *json, const char *atlas, const char *motion, float duration) {
    Bone::setYDown(false);
    std::unique_ptr<Source> source(new Source(json, atlas, motion));
    if (std::abs(source->clip->getDuration() - duration) > 0.00001f) return nullptr;
    return source.release();
}
void multi_drop_source(Source *source) { delete source; }

Group *multi_group(Source *source, int mode, const float *phases, size_t n) {
    auto *g = new Group{static_cast<Mode>(mode), {}};
    g->actors.reserve(n);
    for (size_t i = 0; i < n; ++i)
        g->actors.emplace_back(new Actor(*source, g->mode, phases[i]));
    return g;
}

void multi_step(Group *g) {
    for (const auto &actor : g->actors) actor->tick(g->mode, 1.f / 60.f);
}

// Copy only after timing. Limit writes to the caller's exact capacity.
bool multi_copy(Group *g, size_t i, float *out, size_t count) {
    if (i >= g->actors.size()) return false;
    const auto &actor = *g->actors[i];
    if (g->mode != Commands) {
        if (actor.used != count) return false;
        if (count) std::memcpy(out, actor.xy.data(), count * sizeof(float));
        return true;
    }
    for (auto *cmd = actor.commands; cmd; cmd = cmd->next) {
        const size_t n = 2 * size_t(cmd->numVertices);
        if (n > count) return false;
        if (n) std::memcpy(out, cmd->positions, n * sizeof(float));
        out += n;
        count -= n;
    }
    return count == 0;
}
void multi_drop_group(Group *g) { delete g; }
}
