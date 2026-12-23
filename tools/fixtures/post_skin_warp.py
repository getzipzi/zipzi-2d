"""Plot reopened post_skin_warp example geometry. Requires Pillow and ffmpeg."""

import csv
import json
import math
import os
import subprocess
import sys
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

ROOT = Path(sys.argv[1])
FFMPEG = os.environ.get("FFMPEG", "ffmpeg")
FONT = os.environ.get(
    "REVIEW_FONT", "/System/Library/Fonts/Supplemental/Arial Bold.ttf"
)
CASES = [
    ("M1", "Turn and swing", "source bound swing", 90),
    ("M2", "Independent crossing points", "source split", 30),
    ("M3", "Bind at 0 vs +30 degrees", "front side", 90),
    ("M4", "Rotation, scale and reflection", "source swing", 90),
    ("P1", "Stop at frame 12", "warp rigid drive", 12),
    ("P2", "Horizontal input", "plain compress tilt curve", 15),
    (
        "P2",
        "Same input with physics",
        "plain_wind compress_wind tilt_wind curve_wind",
        30,
    ),
]
GRID = "--grid" in sys.argv[2:]
if GRID:
    CASES = [
        ("W1", "Layer alignment", "source layers", 60),
        ("W2", "Tip detail at a half-cell", "coarse fine mesh", 30),
        ("W3", "Crossing points", "shared4 shared16 separate", 30),
        ("W4", "Resampling after binding", "original dense roundtrip", 100),
        *CASES[4:],
    ]

if "--combined" in sys.argv[2:]:
    CASES = [
        ("X1", "Group motion and tip correction", "Main Tip Both", 45),
        ("X2", "Double motion", "Once Twice Corrected", 30),
    ]

if "--anchors" in sys.argv[2:]:
    CASES = [
        ("A1", "Warp anchor", "Static Point Tangent", 30),
        ("A2", "Rotation anchor", "Static Point Tangent", 30),
    ]

W, H = 1200, 720
INK = "#1c2a41"
FONTS = {s: ImageFont.truetype(FONT, 2 * s) for s in (16, 20, 32)}
COLORS = [("#4055ac", "#2b3c80", "#94afff"), ("#c36039", "#993e2c", "#ffb679")]


def draw_frame(case, title, data, frame, clean):
    image = Image.new("RGB", (2 * W, 2 * H), "#f4f2ec")
    pen = ImageDraw.Draw(image)

    def label(x, y, text, size=20, color=INK, anchor="lm"):
        pen.text((2 * x, 2 * y), text, font=FONTS[size], fill=color, anchor=anchor)

    label(36, 39, f"{case}   /   {title}", 32)
    label(1164, 41, f"FRAME   {frame:03}   /   {len(next(iter(data.values()))) - 1}", 20, anchor="rm")
    width = 1140 / len(data)
    for i, (mode, rows) in enumerate(data.items()):
        x = 30 + width * i
        mid = x + width / 2
        pen.rounded_rectangle(
            (2 * x + 10, 156, 2 * (x + width) - 10, 1284), 27, fill="#fffefd"
        )
        label(mid, 111, mode.removesuffix("_wind").upper(), anchor="mm")
        scale = 1.66 if case in ("M4", "A2") else 1.96

        def xy(point, mid=mid, scale=scale):
            return (2 * (mid + point[0] * scale), 2 * (558 - point[1] * scale))

        for y in range(0, 201, 50):
            pen.line([xy((-55, y)), xy((55, y))], "#e5e7eb", 2)
        row = rows[frame]
        for points, (base, dark, light) in zip(row["locks"], COLORS):
            left, center, right = [points[k::3] for k in range(3)]
            for a, b, color in [(left, right, base), (center, right, dark)]:
                pen.polygon([xy(p) for p in a + b[::-1]], color)
            pen.line(
                [
                    xy(((a[0] + b[0]) / 2, (a[1] + b[1]) / 2))
                    for a, b in zip(left[3:15], center[3:15])
                ],
                light,
                5,
            )
        for overlay, fill in zip(
            row.get("layers", []), ["#293777", "#96b4ff", "#e9faff"]
        ):
            pen.polygon([xy(p) for p in overlay[::3] + overlay[2::3][::-1]], fill)
        if not clean:
            if case == "W2":
                # Magnified screen-space offset relative to the stationary tip.
                tx, ty = xy((-12.5, 25.0))
                pen.line([(tx, ty + 22), (tx, ty + 46)], INK, 2)
                x, y = xy(row["locks"][0][61])
                pen.line([(tx, ty + 35), (tx + (x - tx) * 8, ty + 35)], "#28a79b", 7)
                label(mid, 155, "Tip delta   /   8x indicator", 16, anchor="mm")
            if case == "W4":
                for a, b in zip(data["original"][frame]["locks"], row["locks"]):
                    for p, q in zip(a, b):
                        if math.dist(p, q) > 0.03:
                            pen.line(
                                [xy(p), xy([v + (w - v) * 12 for v, w in zip(p, q)])],
                                "#ed3974",
                                3,
                            )
                label(mid, 155, "Difference   /   12x", 16, anchor="mm")
            for j, points in enumerate(row["locks"]):
                pen.line(
                    [
                        xy(r["locks"][j][61])
                        for r in rows[max(0, frame - 30) : frame + 1]
                    ],
                    COLORS[j][0],
                    4,
                )
                for k, color in [(1, "#ff6565"), (43, "#ffd149"), (61, "#30ddce")]:
                    px, py = xy(points[k])
                    pen.ellipse(
                        (px - 10, py - 10, px + 10, py + 10),
                        color,
                        outline=INK,
                        width=3,
                    )
            k = 43 if case in {"M2", "W3"} else 61
            a, b = row["locks"][0][k]
            dx, dy = rows[0]["locks"][0][k]
            label(
                mid,
                612,
                f"{'C' if k == 43 else 'T'}  /  Indigo    {a - dx:+.2f}    {b - dy:+.2f}",
                16,
                anchor="mm",
            )
    label(
        36,
        679,
        "SKINNED WARP     /     0.5x" if GRID or case.startswith("X") else "POST-SKIN WARP     /     0.5x",
        16,
    )
    if not clean:
        label(
            1164,
            679,
            "Red   Root       Yellow   Crossing       Teal   Tip       /       Delta XY from frame 0",
            16,
            anchor="rm",
        )
    return image.resize((W, H), Image.Resampling.LANCZOS)


def movie(path, frames):
    with subprocess.Popen(
        [
            FFMPEG,
            "-loglevel",
            "error",
            "-y",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
            "-s",
            f"{W}x{H}",
            "-r",
            "30",
            "-i",
            "-",
            "-c:v",
            "libx264",
            "-preset",
            "fast",
            "-crf",
            "17",
            "-pix_fmt",
            "yuv420p",
            "-movflags",
            "+faststart",
            str(path),
        ],
        stdin=subprocess.PIPE,
    ) as process:
        for image in frames:
            process.stdin.write(image.tobytes())
        process.stdin.close()
        if process.wait():
            raise RuntimeError(path)


def review():
    for case, title, modes, peak in CASES:
        folder = ROOT / case
        data = {
            m: json.loads((folder / f"{m}.json").read_text()) for m in modes.split()
        }
        stem = "physics" if "_wind" in modes else "compare"
        count = len(next(iter(data.values())))
        if case.startswith("A"):
            for mode in ("Point", "Tangent"):
                distances = []
                for a, b in zip(data["Static"], data[mode]):
                    for original, driven in zip(a["locks"], b["locks"]):
                        assert math.dist(original[1], driven[1]) < 0.0001
                        distances.append(math.dist(original[61], driven[61]))
                assert max(distances) > 0.1
        if case == "X2":
            for name, frame, expected in [
                ("Once", 30, 10), ("Twice", 30, 20), ("Corrected", 30, 10), ("Corrected", 60, 12)
            ]:
                rows = data[name]
                delta = rows[frame]["locks"][0][61][0] - rows[0]["locks"][0][61][0]
                assert abs(delta - expected) < 0.0001, (name, delta)
        if case == "X1":
            for a, b in zip(data["Main"], data["Both"]):
                assert a["locks"][0][:-3] == b["locks"][0][:-3]
                assert a["layers"] == b["layers"]
            assert data["Main"][90]["locks"][0][-3:] != data["Both"][90]["locks"][0][-3:]
        if case == "P2":
            assert all(
                [r["bones"] for r in rows]
                == [r["bones"] for r in next(iter(data.values()))]
                for rows in data.values()
            )
        if case == "W1":
            for row in data["layers"]:
                for layer, k in zip(row["layers"], [30, 26, 19], strict=True):
                    assert math.dist(layer[k], row["locks"][0][31]) < 1e-4
        if case == "W2":
            for mode, rows in data.items():
                assert (
                    abs(
                        rows[30]["locks"][0][61][0]
                        - rows[0]["locks"][0][61][0]
                        - (0 if mode == "coarse" else 4)
                    )
                    < 1e-4
                )
        if case == "W3":
            for mode, rows in data.items():
                assert (
                    abs(
                        math.dist(*[lock[43] for lock in rows[30]["locks"]])
                        - (16 if mode == "separate" else 0)
                    )
                    < 1e-4
                )
        if case == "W4":
            with (folder / "error.csv").open("w", newline="") as file:
                out = csv.writer(file)
                out.writerow(["mode", "frame", "distance", "lock", "vertex_id"])
                for mode in ("dense", "roundtrip"):
                    for i, (a, b) in enumerate(
                        zip(data["original"], data[mode], strict=True)
                    ):
                        error = max(
                            (math.dist(p, q), j, k + 1)
                            for j in range(2)
                            for k, (p, q) in enumerate(
                                zip(a["locks"][j], b["locks"][j], strict=True)
                            )
                        )
                        out.writerow([mode, i, *error])
        if case == "M1":
            error = max(
                math.dist(p, q)
                for a, b in zip(data["source"], data["bound"])
                for u, v in zip(a["locks"], b["locks"])
                for p, q in zip(u, v)
            )
            print("Max M1 rest error", error, flush=True)
            assert error < 0.0001
        with (folder / f"{stem}.csv").open("w", newline="") as file:
            out = csv.writer(file)
            out.writerow(
                [
                    "mode",
                    "frame",
                    "lock",
                    "Rx",
                    "Ry",
                    "Cx",
                    "Cy",
                    "Tx",
                    "Ty",
                    "bone_tip_x",
                    "bone_tip_y",
                ]
            )
            for mode, rows in data.items():
                for r in rows:
                    for j, lock in enumerate(r["locks"]):
                        bone = r["bones"][-1 if j else (3 if case.startswith("A") else 2)]
                        tip = [
                            a + 70 * b for a, b in zip(bone["origin"], bone["x_axis"])
                        ]
                        out.writerow(
                            [mode, r["frame"], j, *lock[1], *lock[43], *lock[61], *tip]
                        )
        for f in {0, 20, 40, 60, 80, 100, 120} if case == "W4" else {0, peak, 60, 90, count - 1}:
            draw_frame(case, title, data, f, False).save(folder / f"{stem}-{f:03}.png")
        movie(
            folder / f"{stem}-clean.mp4",
            (draw_frame(case, title, data, f, True) for f in range(count)),
        )
        for f in range(count):
            yield draw_frame(case, title, data, f, False)


if __name__ == "__main__":
    movie(ROOT / "overview.mp4", review())
