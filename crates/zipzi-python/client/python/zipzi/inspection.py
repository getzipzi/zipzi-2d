"""Diagnostics over frozen Session jobs and observation packets.

Bone picking, framing, geometry comparison and interval scanning use the base client.
Image annotation and comparison (`vertex_weight_pies`, `compare_packets` and
`frame_ghost_packets`)
require the optional `zipzi[inspection]` Pillow dependency.
"""

from __future__ import annotations

from collections.abc import Callable, Iterable, Iterator, Mapping, Sequence
from dataclasses import dataclass, replace
from io import BytesIO
import json
import math
from typing import Any, TYPE_CHECKING, cast

if TYPE_CHECKING:
    from PIL.Image import Image as PillowImage

from . import values as v
from ._kernel import Job, Session
from .docs.recipes import observation_packets, read_all

type Packet = tuple[Mapping[str, Any], bytes]
type Bounds = tuple[float, float, float, float]


def _payload(job: Job[Any]) -> bytes:
    with job:
        job.wait()
        with job.blob() as blob:
            return read_all(blob)


def _one(pose: v.SampleInput, index: int) -> v.SampleInput:
    if isinstance(pose, (v.SampleInputAnimation, v.SampleInputClip)):
        return replace(pose, times=(pose.times[index],))
    if isinstance(pose, v.SampleInputParameters):
        return replace(pose, values=(pose.values[index],))
    raise ValueError("Unsupported pose type")


@dataclass(frozen=True)
class BonePixelHit:
    """One candidate from the selected frame, identified by bone_id, name and optional parent_id.

    part is "handle" for a pivot or controller and "shaft" for a bone body.
    distance_px is measured to the pivot center or clipped shaft centerline in PNG pixels."""

    bone_id: str
    name: str
    parent_id: str | None
    part: str
    distance_px: float


def _bone_picking(packet: Packet) -> Mapping[str, Any]:
    data = packet[0].get("bones", {}).get("picking")
    if data is None:
        raise ValueError("Observe with BoneOverlay(pickable=True) to pick bones from this packet")
    return data


def pick_bones(
    packet: Packet, x: float, y: float, *, radius_px: float = 5.0,
) -> tuple[BonePixelHit, ...]:
    """Find visible bone candidates in original PNG pixels, measured from the top left.

    Pass the decoded (header, png) pair captured with BoneOverlay(pickable=True).
    Picking runs offline. Handles (including a controller's enclosing disk)
    rank before shafts underneath. Overlaps return multiple candidates, ordered by
    proximity within each group, then topmost draw order. The radius adds tolerance
    outside the geometry. An empty tuple means no hit. Text and axis guides are ignored.
    """
    header = packet[0]
    data = _bone_picking(packet)
    if not (0 <= x < header["width"] and 0 <= y < header["height"]):
        raise ValueError("Point lies outside the original observation PNG")
    if not math.isfinite(radius_px) or radius_px < 0:
        raise ValueError("radius_px must be finite and nonnegative")
    ranked = []
    for order, target in enumerate(data["targets"]):
        ox, oy = target["root"]
        tx, ty = target["tip"]
        dx, dy = x - ox, y - oy
        distance = math.hypot(dx, dy)
        gap = max(0.0, distance - target["handle_radius"])
        rank = (0 if gap == 0 else 2, gap, distance)
        part = "handle"
        if target["shaft"] is not None and gap > 0:
            start, end, shoulder, width = target["shaft"]
            length = math.hypot(tx - ox, ty - oy)
            ux, uy = (tx - ox) / length, (ty - oy) / length
            along = dx * ux + dy * uy
            station = min(end, max(start, along))
            across = abs(dy * ux - dx * uy)
            taper = min(station / shoulder, (length - station) / (length - shoulder))
            shaft_gap = math.hypot(along - station, max(0.0, across - width * taper - 0.7))
            shaft_distance = math.hypot(along - station, across)
            shaft_rank = (1 if shaft_gap == 0 else 2, shaft_gap, shaft_distance)
            if shaft_rank < rank:
                rank, part, distance = shaft_rank, "shaft", shaft_distance
        if rank[1] <= radius_px:
            hit = BonePixelHit(target["bone_id"], target["name"], target["parent_id"], part, distance)
            ranked.append((rank, -order, hit))
    return tuple(hit for _, _, hit in sorted(ranked, key=lambda entry: entry[:2]))


def preview_bone_chain(session: Session, packet: Packet, bone_id: str) -> Packet:
    """Redraw the picked bone and its unbranched child chain on the original artwork.

    Follows the sole displayed child until a leaf or fork. Uses this packet's exact
    pose, view and published or Draft source. A stale source fails through observe().
    Returns (header, png). Read header["bones"]["options"]["selection"]["ids"]
    for the ordered chain. A different session or unknown target ID raises ValueError.
    """
    data = _bone_picking(packet)
    targets = data["targets"]
    if not any(t["bone_id"] == bone_id for t in targets):
        raise ValueError("bone_id is not a pick target in this packet")
    children: dict[str, list[str]] = {}
    for target in targets:
        parent = target["parent_id"]
        if parent is not None:
            children.setdefault(parent, []).append(target["bone_id"])
    ids = [bone_id]
    seen = {bone_id}
    while len(next_ids := children.get(ids[-1], [])) == 1:
        child = next_ids[0]
        if child in seen:
            raise ValueError("Cycle in observation bone hierarchy")
        ids.append(child)
        seen.add(child)
    source = v.QuerySource.from_wire(packet[0]["source"])
    if isinstance(source, v.QuerySourcePublished):
        owner = source.value.session
    elif isinstance(source, v.QuerySourceDraft):
        owner = source.value.base.session
    else:
        raise ValueError("Unsupported observation source")
    if owner != session.id:
        raise ValueError("Observation belongs to a different session")
    pose = v.SampleInput.from_wire(data["pose"])
    view = v.ObservationView.from_wire(data["view"])
    if view.bones is None:
        raise ValueError("Missing bone overlay in observation view")
    overlay = replace(view.bones, selection=v.BoneSelection(ids=tuple(ids)))
    (preview,) = observation_packets(_payload(session.observe(pose, replace(view, bones=overlay), source=source)))
    return preview


def observe_framed(
    session: Session,
    pose: v.SampleInput,
    view: v.ObservationView,
    query: v.SpatialQueryBounds | v.SpatialQueryBoneBounds,
    *,
    follow: bool = False,
    fallback: Bounds | None = None,
    source: v.QuerySource | None = None,
    visible_region: tuple[int, int, int, int] | None = None,
) -> Iterator[tuple[dict[str, Any], Packet | None]]:
    """Yield (framing status, packet or None) for each pose using a fixed union or per-frame ROI.

    Padding and aspect ratio come from `view`. Set `follow=True` to track each
    frame independently, `fallback` when no bounds are found, and `visible_region`
    with `SpatialQueryBounds` to frame only visible pixels inside a pixel rectangle.
    """
    source = session.source if source is None else source
    request = v.SampleRequest(input=pose, queries=(query,))
    frames = json.loads(_payload(session.samples(request, source=source)))["frames"]
    boxes: list[Bounds | None] = []
    reasons: list[str | None] = []
    for index, frame in enumerate(frames):
        result = frame["spatial"][0]["value"]
        if isinstance(query, v.SpatialQueryBounds):
            if visible_region is None:
                boxes.append(result["model_bounds"])
                reasons.append(result.get("empty_reason"))
            else:
                options = replace(
                    view.diagnostics or v.ObservationDiagnostics(),
                    pixels=v.ObservationPixels(region=visible_region, threshold=1),
                )
                (packet,) = observation_packets(
                    _payload(
                        session.observe(
                            _one(pose, index),
                            replace(view, diagnostics=options),
                            source=source,
                        )
                    )
                )
                header = packet[0]
                probe = header["diagnostics"]["pixels"]
                if probe["attribution"] != "source_over":
                    raise ValueError("Visible framing requires source-over attribution")
                mesh_ids = set(result["mesh_ids"])
                included = [
                    layer["bounds"]
                    for layer in probe["layers"]
                    if layer["mesh_id"] in mesh_ids and layer["bounds"]
                ]
                if included:
                    ox, oy = header["view"]["offset"]
                    s = header["view"]["scale"]
                    boxes.append(
                        (
                            (min(b[0] for b in included) - ox) / s,
                            (oy - max(b[3] for b in included)) / s,
                            (max(b[2] for b in included) - ox) / s,
                            (oy - min(b[1] for b in included)) / s,
                        )
                    )
                    reasons.append(None)
                else:
                    boxes.append(None)
                    reasons.append("no_visible_pixels_in_region")
        else:
            if visible_region is not None:
                raise ValueError("Visible framing requires mesh or Part targets")
            boxes.append(result)
            reasons.append(None if result else "empty_selection")
    valid = [b for b in boxes if b is not None]
    union = (
        (
            min(b[0] for b in valid),
            min(b[1] for b in valid),
            max(b[2] for b in valid),
            max(b[3] for b in valid),
        )
        if valid
        else None
    )
    previous = None
    for index, box in enumerate(boxes):
        target = box if follow else union
        status = "follow" if follow else "fixed"
        if target is None:
            target = previous or fallback
            status = "previous" if previous else "fallback" if fallback else "empty"
        framing = dict(
            index=index, status=status, empty_reason=reasons[index], bounds=box
        )
        if target is None:
            yield framing, None
            continue
        l, t, r, b = target
        # A point or a line needs positive extent on both axes for ObservationView.
        roi = (
            l - 0.5 if l == r else l,
            t - 0.5 if t == b else t,
            r + 0.5 if l == r else r,
            b + 0.5 if t == b else b,
        )
        if box is not None:
            previous = roi
        (packet,) = observation_packets(
            _payload(
                session.observe(
                    _one(pose, index), replace(view, roi=roi), source=source
                )
            )
        )
        yield framing, packet


def _display(
    packet: Packet, background: tuple[int, int, int]
) -> tuple[PillowImage, PillowImage, str | None]:
    from PIL import Image, ImageChops, ImageOps

    header, png = packet
    with Image.open(BytesIO(png), formats=("PNG",)) as source:
        if source.width > 4096 or source.height > 4096:
            raise ValueError("Observation exceeds 4096 pixels per side")
        if (
            header.get("width", source.width),
            header.get("height", source.height),
        ) != source.size:
            raise ValueError("PNG extent differs from header")
        rgba = source.convert("RGBA")
    alpha = rgba.getchannel("A")
    mode = header.get(
        "alpha_mode", "premultiplied" if "input_sha256" in header else None
    )
    if mode not in ("premultiplied", "straight", None):
        raise ValueError("Unknown alpha representation")
    rgb = rgba.convert("RGB")
    if mode != "premultiplied":
        rgb = Image.composite(rgb, Image.new("RGB", rgb.size), alpha)
    backdrop = Image.composite(
        Image.new("RGB", rgb.size, background),
        Image.new("RGB", rgb.size),
        ImageOps.invert(alpha),
    )
    return ImageChops.add(rgb, backdrop), alpha, mode


def _png(image: PillowImage) -> bytes:
    output = BytesIO()
    image.save(output, format="PNG")
    return output.getvalue()


def frame_ghost_packets(
    packets: Sequence[Packet],
    current: int,
    *,
    before: int = 1,
    after: int = 1,
    opacity: float = 0.32,
    background: tuple[int, int, int] = (255, 255, 255),
) -> Packet:
    """Show adjacent registered poses around the current pose for visual review.

    Earlier poses use blue and later poses use orange. The current image stays
    intact and ghosts show through its transparent pixels. Every selected packet
    must have the same dimensions and exact observation ROI, offset and scale.
    Returns a derived packet with the current image metadata and an
    `frame_ghosts` legend in its header. Requires `zipzi[inspection]` (Pillow).
    This performs no host calls.
    """
    from PIL import Image, ImageChops, ImageDraw, ImageOps

    if not packets or type(current) is not int or not 0 <= current < len(packets):
        raise ValueError("current must identify a packet")
    if (
        type(before) is not int
        or type(after) is not int
        or not 0 <= before <= 8
        or not 0 <= after <= 8
    ):
        raise ValueError("before and after must be integers in 0..8")
    if not math.isfinite(opacity) or not 0 <= opacity <= 1:
        raise ValueError("opacity must be finite and in 0..1")
    if (
        len(background) != 3
        or any(type(channel) is not int or not 0 <= channel <= 255 for channel in background)
    ):
        raise ValueError("background must contain three bytes")

    def registration(header: Mapping[str, Any]) -> tuple[Any, ...]:
        view = header.get("view")
        if not isinstance(view, Mapping):
            raise ValueError("Every packet must include observation view metadata")
        roi, offset, scale = (view.get(key) for key in ("roi", "offset", "scale"))
        if (
            not isinstance(roi, (list, tuple))
            or len(roi) != 4
            or not isinstance(offset, (list, tuple))
            or len(offset) != 2
            or not isinstance(scale, (int, float))
        ):
            raise ValueError("Every packet must include a valid observation view")
        coordinates = (*roi, *offset, scale)
        if not all(
            isinstance(value, (int, float)) and math.isfinite(value)
            for value in coordinates
        ) or scale <= 0 or roi[0] >= roi[2] or roi[1] >= roi[3]:
            raise ValueError("Every packet must include a valid observation view")
        return (
            header.get("width"),
            header.get("height"),
            tuple(roi),
            tuple(offset),
            scale,
        )

    target = registration(packets[current][0])
    indices = {current}
    indices.update(
        current - distance
        for distance in range(1, before + 1)
        if current - distance >= 0
    )
    indices.update(
        current + distance
        for distance in range(1, after + 1)
        if current + distance < len(packets)
    )
    if any(registration(packets[index][0]) != target for index in indices):
        raise ValueError("Frame ghost packets must use the same registered view and extent")

    current_rgb, current_alpha, _ = _display(packets[current], background)
    width, height = current_rgb.size
    if width * height * len(indices) > 16 * 1024 * 1024:
        raise ValueError("Selected onion range exceeds the 16-megapixel budget")
    canvas = current_rgb.convert("RGBA")
    canvas.putalpha(255)
    legend: list[dict[str, Any]] = []

    def frame_label(index: int) -> str:
        header = packets[index][0]
        time = header.get("time_seconds", header.get("time"))
        label = f"frame {index}"
        if isinstance(time, (int, float)) and math.isfinite(time):
            label += f" · {time:.3f}s"
        return label

    neighbors = [
        (current - distance, "earlier", distance)
        for distance in range(1, before + 1)
        if current - distance >= 0
    ]
    neighbors.extend(
        (current + distance, "later", distance)
        for distance in range(1, after + 1)
        if current + distance < len(packets)
    )
    for index, direction, distance in sorted(neighbors, key=lambda row: row[0]):
        color = (24, 166, 255) if direction == "earlier" else (255, 102, 82)
        attenuation = opacity / (1.0 + 0.32 * (distance - 1))
        _, neighbor_alpha, _ = _display(packets[index], background)
        alpha = ImageChops.multiply(
            neighbor_alpha.point(lambda value: round(value * attenuation)),
            ImageOps.invert(current_alpha),
        )
        tint = Image.new("RGBA", (width, height), (*color, 0))
        tint.putalpha(alpha)
        canvas.alpha_composite(tint)
        legend.append({"direction": direction, "frame": index, "label": frame_label(index)})

    legend_height = 30
    output = Image.new("RGB", (width, height + legend_height), background)
    output.paste(canvas.convert("RGB"), (0, 0))
    draw = ImageDraw.Draw(output)
    draw.rectangle((0, height, width, height + legend_height), fill=(248, 248, 248))
    draw.text(
        (8, height + 8),
        "EARLIER  blue    CURRENT  artwork    LATER  orange",
        fill=(30, 30, 30),
    )

    result_header = dict(packets[current][0])
    result_header.pop("png_bytes", None)
    result_header.pop("input_sha256", None)
    result_header.pop("render_digest", None)
    result_header.pop("view", None)
    result_header["width"] = width
    result_header["height"] = height + legend_height
    result_header["alpha_mode"] = "straight"
    result_header["source_view"] = packets[current][0].get("view")
    result_header["frame_ghosts"] = {
        "current": {"frame": current, "label": frame_label(current)},
        "opacity": opacity,
        "background": background,
        "before": before,
        "after": after,
        "legend": legend,
        "derived_from_observations": True,
    }
    return result_header, _png(output)


def vertex_weight_pies(
    packet: Packet, samples: Mapping[str, Any], *batches: Mapping[str, Any]
) -> bytes:
    """Annotate a whole-mesh packet with sampled vertices from the same source and pose.

    Pass decoded SampleRequest results with skin_weights enabled. Additional batches
    may supply more vertex IDs for the same mesh and pose sequence. Requires
    `zipzi[inspection]` (Pillow) and performs no host calls.
    """
    from struct import pack
    from PIL import Image, ImageDraw

    header, png = packet
    surface = header.get("skin_weights")
    if not surface or surface["bone_id"] is not None:
        raise ValueError("Vertex pies require a whole-mesh weight surface")
    if header.get("bones", {}).get("options", {}).get("skeleton_only"):
        raise ValueError("Vertex pies require the mesh surface")
    palette: dict[str, tuple[int, tuple[int, int, int]]] = {}
    for index, entry in enumerate(surface["palette"]):
        r, g, b = entry["rgb"]
        palette[entry["bone_id"]] = (index, (r, g, b))

    radius = max(5, min(15, round(min(header["width"], header["height"]) / 60)))
    rim = radius + 1
    scale = header["view"]["scale"]
    ox, oy = header["view"]["offset"]
    surface_parameters = {key: pack("!f", value) for key, value in header["parameters"].items()}
    surface_time = pack("!f", header["time"]) if "time" in header else None
    image = None
    draw = None
    for batch in (samples, *batches):
        if (batch["source"], batch["content"]) != (header["source"], header["content"]):
            raise ValueError("Surface and vertex samples belong to different sources")
        frame = batch["frames"][header["index"]]
        weights = frame["skin_weights"]
        # Frame JSON and PNG headers can spell the same Rust f32 differently.
        parameters = {p["id"]: pack("!f", p["value"]) for p in frame["geometry"]["parameters"]}
        animation: Mapping[str, Any] | None = frame.get("animation")
        time = animation.get("time") if animation is not None else None
        if (
            weights["mesh_id"] != surface["mesh_id"]
            or (None if time is None else pack("!f", time)) != surface_time
            or parameters != surface_parameters
        ):
            raise ValueError("Surface and vertex samples must select the same mesh and pose")
        if not surface["visible"] and not surface["options"]["include_hidden"]:
            continue
        for vertex in weights["vertices"]:
            point = vertex["position"]
            x, y = round(ox + point["x"] * scale), round(oy - point["y"] * scale)
            if not (-rim <= x < header["width"] + rim and -rim <= y < header["height"] + rim):
                continue
            shares: dict[str, float] = {}
            for influence in vertex["influences"]:
                bone, weight = influence["bone_id"], influence["weight"]
                if weight > 0:
                    shares[bone] = shares.get(bone, 0.0) + weight
            if not shares:
                continue
            if draw is None:
                with Image.open(BytesIO(png)) as base:
                    image = base.convert("RGBA")
                draw = ImageDraw.Draw(image)
            draw.ellipse((x - rim, y - rim, x + rim, y + rim), fill=(26, 31, 40, 255))
            bounds = (x - radius, y - radius, x + radius, y + radius)
            total = sum(shares.values())
            angle = -90.0
            for bone in sorted(shares, key=lambda b: palette[b][0]):
                end = angle + 360 * shares[bone] / total
                draw.pieslice(bounds, angle, end, fill=(*palette[bone][1], 255))
                angle = end
    return png if image is None else _png(image)


def compare_packets(
    reference: Packet,
    current: Packet,
    *,
    background: tuple[int, int, int] = (255, 255, 255),
    region: tuple[int, int, int, int] | None = None,
    visible_runs: Iterable[tuple[int, int, int]] | None = None,
    threshold: int = 0,
) -> dict[str, Any]:
    """Compare two registered observation packets by pixel color and alpha deltas.

    `region` is `(left, top, right, bottom)` and `visible_runs` entries are
    `(y, left, right)`, both with exclusive upper bounds. Requires
    `zipzi[inspection]` (Pillow).
    """
    from PIL import Image, ImageChops, ImageDraw, ImageOps

    if not 0 <= threshold <= 255:
        raise ValueError("threshold must be in 0..255")
    a, aa, am = _display(reference, background)
    b, ba, bm = _display(current, background)
    result = dict(reference=reference[0], current=current[0], background=background)

    def registration(header: Mapping[str, Any]) -> tuple[float, ...] | None:
        view = header.get("view")
        if not isinstance(view, Mapping):
            return None
        view = cast(Mapping[str, Any], view)
        roi, offset, scale = (view.get(k) for k in ("roi", "offset", "scale"))
        if not isinstance(roi, (list, tuple)) or not isinstance(offset, (list, tuple)):
            return None
        roi = cast(Sequence[Any], roi)
        offset = cast(Sequence[Any], offset)
        if not isinstance(scale, (float, int)) or scale <= 0:
            return None
        coords = (*roi, *offset, scale)
        if (
            len(roi) != 4
            or len(offset) != 2
            or not all(isinstance(n, (float, int)) and math.isfinite(n) for n in coords)
        ):
            return None
        return coords if roi[0] < roi[2] and roi[1] < roi[3] else None

    reasons: list[str] = []
    ref_view, cur_view = registration(reference[0]), registration(current[0])
    if ref_view is None:
        reasons.append("reference_view_missing_or_invalid")
    if cur_view is None:
        reasons.append("current_view_missing_or_invalid")
    if ref_view is not None and cur_view is not None and ref_view != cur_view:
        reasons.append("view_mismatch")
    if a.size != b.size:
        reasons.append("extent_mismatch")
    if am is None:
        reasons.append("reference_alpha_mode_missing")
    if bm is None:
        reasons.append("current_alpha_mode_missing")
    if reasons:
        return dict(result, status="registration_required", reasons=reasons)
    diff = ImageChops.difference(a, b)
    rgb_delta = ImageChops.lighter(
        ImageChops.lighter(diff.getchannel("R"), diff.getchannel("G")),
        diff.getchannel("B"),
    )
    alpha_delta = ImageChops.difference(aa, ba)
    strength = ImageChops.lighter(rgb_delta, alpha_delta)
    mask = Image.new("L", a.size, 255 if region is None and visible_runs is None else 0)
    painter = ImageDraw.Draw(mask)
    if region is not None:
        l, t, r, bot = region
        if not (0 <= l < r <= a.width and 0 <= t < bot <= a.height):
            raise ValueError("Region outside image")
        painter.rectangle((l, t, r - 1, bot - 1), fill=255)
    if visible_runs is not None:
        if region is not None:
            raise ValueError("Choose a rectangle or visible runs")
        for y, l, r in visible_runs:
            if not (0 <= y < a.height and 0 <= l < r <= a.width):
                raise ValueError("Invalid contour run")
            painter.line((l, y, r - 1, y), fill=255)

    def measure(
        channel: PillowImage, partition: PillowImage | None = None
    ) -> dict[str, Any]:
        # A byte lookup table matches the 8-bit input and avoids optional NumPy typing.
        changed = Image.frombytes(
            "L",
            channel.size,
            channel.tobytes().translate(
                bytes(255 if x > threshold else 0 for x in range(256))
            ),
        )
        if partition is not None:
            changed = ImageChops.multiply(changed, partition)
        return dict(count=changed.histogram()[255], bounds=changed.getbbox())

    return dict(
        result,
        status="registered",
        threshold=threshold,
        changed=measure(strength),
        alpha=measure(alpha_delta),
        color=measure(rgb_delta),
        inside=measure(strength, mask),
        outside=measure(strength, ImageOps.invert(mask)),
    )


def scan_interval(
    session: Session,
    at: Callable[[float], v.SampleInput],
    start: float,
    end: float,
    *,
    budget: int = 32,
    known: Sequence[float] = (),
    max_stretch: float = 2.0,
    min_step: float = 0.0,
    track_vertices: v.SampleSkinWeights | None = None,
    max_deviation: float = 1.0,
    source: v.QuerySource | None = None,
    cancelled: Callable[[], bool] = lambda: False,
    image_metric: Callable[[Session, v.SampleInput, v.QuerySource], float]
    | None = None,
) -> dict[str, Any]:
    """Scan one-pose inputs on a parameter path, clip, or replay timeline.

    `at(position)` must return a single-pose `SampleInputParameters`,
    `SampleInputAnimation` or `SampleInputClip`. Image scores >= 1 trigger refinement.
    """
    from heapq import heappush, heappop

    if not (
        math.isfinite(start)
        and math.isfinite(end)
        and start < end
        and math.isfinite(end - start)
        and math.isfinite(max_deviation)
        and max_deviation > 0
        and 2 <= budget <= 4096
        and math.isfinite(min_step)
        and min_step >= 0
        and math.isfinite(max_stretch)
        and max_stretch > 0
    ):
        raise ValueError("Invalid interval, budget or thresholds")
    source = session.source if source is None else source
    points = sorted({start, end, *known})
    if any(not math.isfinite(t) or t < start or t > end for t in points):
        raise ValueError("Known positions must lie in the interval")
    if track_vertices is not None and len(track_vertices.vertex_ids) * budget > 262144:
        raise ValueError("Vertex tracking exceeds 262144 sampled positions")
    positions: dict[float, list[tuple[float, float]]] = {}
    samples: dict[float, dict[str, Any]] = {}

    stopped = False

    def is_cancelled() -> bool:
        nonlocal stopped
        stopped = stopped or cancelled()
        return stopped

    def sample(t: float) -> None:
        pose = at(t)
        if not isinstance(
            pose,
            (v.SampleInputAnimation, v.SampleInputClip, v.SampleInputParameters),
        ):
            raise ValueError("Unsupported pose type")
        values = (
            pose.times
            if isinstance(pose, (v.SampleInputAnimation, v.SampleInputClip))
            else pose.values
        )
        if len(values) != 1:
            raise ValueError("Each scan input must select one pose")
        (frame,) = json.loads(
            _payload(
                session.samples(
                    v.SampleRequest(
                        input=pose, quality=True, skin_weights=track_vertices
                    ),
                    source=source,
                )
            )
        )["frames"]
        if track_vertices is not None:
            positions[t] = [
                (vtx["position"]["x"], vtx["position"]["y"])
                for vtx in frame["skin_weights"]["vertices"]
            ]
        quality = frame["quality"]
        metrics = {
            "flipped": sum(m["flipped_triangles"] for m in quality),
            "collapsed": sum(m["degenerate_triangles"] for m in quality),
            "stretch": max((m["max_edge_stretch"] or 0 for m in quality), default=0),
        }
        scores = {
            "flipped": metrics["flipped"],
            "collapsed": metrics["collapsed"],
            "stretch": metrics["stretch"] / max_stretch,
        }
        if image_metric is not None and not is_cancelled():
            score = float(image_metric(session, pose, source))
            if not math.isfinite(score):
                raise ValueError("Image score must be finite")
            scores["image"] = score
            metrics["image"] = score
        samples[t] = dict(
            position=t,
            metrics=metrics,
            score=max(scores.values()),
            triggers=[k for k, v in scores.items() if v >= 1],
        )
        if image_metric is not None and stopped:
            samples[t]["image_metric_pending"] = True

    def record_deviation(lo: float, mid: float, hi: float) -> None:
        if track_vertices is None:
            return
        residual = max(
            (
                math.hypot(m[0] - (a[0] + b[0]) / 2, m[1] - (a[1] + b[1]) / 2)
                for a, m, b in zip(
                    positions[lo], positions[mid], positions[hi], strict=True
                )
            ),
            default=0.0,
        )
        samples[mid]["metrics"]["midpoint_deviation"] = residual
        score = residual / max_deviation
        samples[mid]["score"] = max(samples[mid]["score"], score)
        if score >= 1:
            samples[mid]["triggers"].append("midpoint_deviation")

    for t in dict.fromkeys([start, end, *points]):
        if len(samples) >= budget or is_cancelled():
            break
        sample(t)

    anchors = points
    center = start + (end - start) / 2
    if len(points) > 2 and start < center < end and end - start > min_step:
        if center not in samples and len(samples) < budget and not is_cancelled():
            sample(center)
        if center in samples and start in samples and end in samples:
            record_deviation(start, center, end)
            anchors = sorted({*points, center})

    heap: list[tuple[float, float, float, float]] = []
    finished: list[tuple[float, float, str]] = []

    def schedule(lo: float, hi: float, priority: float) -> None:
        mid = lo + (hi - lo) / 2
        if lo in samples and hi in samples and (hi - lo <= min_step or mid in (lo, hi)):
            finished.append((lo, hi, "min_step"))
        else:
            heappush(heap, (-priority, -(hi - lo), lo, hi))

    for lo, hi in zip(anchors, anchors[1:]):
        # Sample every seeded span once before spending the rest on severe spans.
        schedule(lo, hi, math.inf)
    while heap and len(samples) < budget and not is_cancelled():
        item = heappop(heap)
        _, _, lo, hi = item
        mid = lo + (hi - lo) / 2
        sample(mid)
        if stopped:
            heappush(heap, item)
            break
        record_deviation(lo, mid, hi)
        severity = max(samples[t]["score"] for t in (lo, mid, hi))
        for a, b in ((lo, mid), (mid, hi)):
            if severity >= 1:
                schedule(a, b, severity)
            else:
                finished.append((a, b, "criteria"))
    unvisited = [t for t in points if t not in samples]
    if stopped:
        reason = "cancelled"
    elif heap or unvisited:
        reason = "budget"
    elif any(why == "min_step" for _, _, why in finished):
        reason = "min_step"
    else:
        reason = "criteria"
    unresolved = sorted((a, b) for _, _, a, b in heap)
    intervals = sorted([*finished, *((a, b, reason) for a, b in unresolved)])
    ordered = [samples[t] for t in sorted(samples)]
    return dict(
        source=source.to_wire(),
        samples=ordered,
        worst=max(ordered, key=lambda s: s["score"], default=None),
        intervals=[dict(start=a, end=b, stop_reason=why) for a, b, why in intervals],
        unresolved=unresolved,
        unvisited_known=unvisited,
        stop_reason=reason,
    )


def geometry_samples(
    session: Session, pose: v.SampleInput, *, source: v.QuerySource | None = None
) -> list[dict[str, Any]]:
    """Capture both evaluated geometry and its stable vertex table from the same source."""
    source = session.source if source is None else source
    payload = json.loads(
        _payload(session.samples(v.SampleRequest(input=pose), source=source))
    )
    ids = sorted(
        {
            str(d["id"])
            for frame in payload["frames"]
            for d in frame["geometry"]["drawables"]
        }
    )
    authored: dict[str, tuple[tuple[int, ...], tuple[tuple[int, ...], ...]]] = {}
    for start in range(0, len(ids), 64):
        addresses = tuple(
            v.ObjectAddress(kind=v.ObjectKind.MESH, id=m)
            for m in ids[start : start + 64]
        )
        for mesh in session.query(
            v.QueryObjects(addresses=addresses), source=source
        ).records(v.Mesh):
            authored[mesh.id] = (mesh.vertex_ids, mesh.triangles)
    frames: list[dict[str, Any]] = []
    for i, frame in enumerate(payload["frames"]):
        meshes: dict[str, Any] = {}
        for drawable in frame["geometry"]["drawables"]:
            stable_ids, triangles = authored[drawable["id"]]
            meshes[drawable["id"]] = dict(
                positions={
                    k: (p["x"], p["y"])
                    for k, p in zip(stable_ids, drawable["positions"], strict=True)
                },
                triangles=list(triangles),
                visible=drawable["enabled"] and drawable["visible"] and drawable["opacity"] > 0,
            )
        frames.append(
            dict(
                source=payload["source"],
                content=payload["content"],
                index=i,
                parameters={
                    p["id"]: p["value"] for p in frame["geometry"]["parameters"]
                },
                time=frame["animation"]["time"] if frame["animation"] else None,
                meshes=meshes,
            )
        )
    return frames


def compare_geometry(
    reference: Mapping[str, Any], current: Mapping[str, Any]
) -> dict[str, Any]:
    """Compare stable vertex identities and oriented triangle connectivity across two captures."""
    from collections import Counter

    def canonical(tri: Sequence[int]) -> tuple[int, int, int]:
        a, b, c = tri
        return min((a, b, c), (b, c, a), (c, a, b))

    def area(pa: Sequence[float], pb: Sequence[float], pc: Sequence[float]) -> float:
        return (
            (pb[0] - pa[0]) * (pc[1] - pa[1]) - (pb[1] - pa[1]) * (pc[0] - pa[0])
        ) / 2

    result: dict[str, Any] = {}
    old = reference["meshes"]
    new = current["meshes"]
    for mesh in sorted(old.keys() | new.keys()):
        if mesh not in old or mesh not in new:
            result[mesh] = dict(status="added" if mesh in new else "removed")
            continue
        before, after = old[mesh]["positions"], new[mesh]["positions"]
        tris = Counter(canonical(t) for t in old[mesh]["triangles"])
        other = Counter(canonical(t) for t in new[mesh]["triangles"])
        if before.keys() != after.keys() or tris != other:
            result[mesh] = dict(
                status="topology_changed",
                removed_vertices=sorted(before.keys() - after.keys()),
                added_vertices=sorted(after.keys() - before.keys()),
                removed_triangles=list((tris - other).elements()),
                added_triangles=list((other - tris).elements()),
            )
            continue
        metrics: list[dict[str, Any]] = []
        for tri in old[mesh]["triangles"]:
            a, b, c = (before[k] for k in tri)
            x, y, z = (after[k] for k in tri)
            first, second = area(a, b, c), area(x, y, z)
            edges = [
                (math.dist(u, v), math.dist(p, q))
                for u, v, p, q in ((a, b, x, y), (b, c, y, z), (c, a, z, x))
            ]
            metrics.append(
                dict(
                    vertex_ids=tri,
                    reference_area=first,
                    current_area=second,
                    relative_area=second / first if first else None,
                    flipped=first * second < 0,
                    edge_ratios=[q / p if p else None for p, q in edges],
                )
            )
        result[mesh] = dict(
            status="matched",
            displacement={
                k: (after[k][0] - p[0], after[k][1] - p[1]) for k, p in before.items()
            },
            triangles=metrics,
        )
    return dict(
        reference={k: v for k, v in reference.items() if k != "meshes"},
        current={k: v for k, v in current.items() if k != "meshes"},
        meshes=result,
    )


__all__ = [
    "Packet",
    "Bounds",
    "BonePixelHit",
    "pick_bones",
    "preview_bone_chain",
    "observe_framed",
    "vertex_weight_pies",
    "compare_packets",
    "frame_ghost_packets",
    "scan_interval",
    "geometry_samples",
    "compare_geometry",
]
