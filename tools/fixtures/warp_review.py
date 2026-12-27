"""Assemble local review files after generating the Mesh, Warp, combined and surface cases."""
from html import escape
from pathlib import Path
import re
from zipfile import ZIP_DEFLATED, ZipFile

ROOT = Path("target")
PLANS = Path("docs/archive/plans")
GROUPS = {
    "post-review": ("Mesh", "M1 M2 M3 M4 P1 P2"),
    "warp-review": ("Warp", "W1 W2 W3 W4 P1 P2"),
    "combined": ("组合", "X1 X2"),
    "surface-review": ("表面锚定", "A1 A2"),
}
GUIDES = (
    "warp-skinning", "warp-skinning-examples", "post-skin-warp-review",
    "skinned-warp-review", "fish-rig-regression", "surface-anchor-review",
)
PAGE = """<!doctype html><html lang="zh-CN"><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1"><title>Zipzi 混合建模审阅</title>
<style>
body{background:#f6f4ef;color:#18293a;max-width:1100px;margin:auto;padding:4vw;font:16px/1.7 system-ui}
a{color:#155ba1;text-decoration:none;display:inline-block;margin-right:1em}a:hover{text-decoration:underline}
h1{font-size:clamp(28px,5vw,52px);margin:.4em 0}h2{margin:2em 0 .6em}
main{display:grid;grid-template-columns:repeat(auto-fit,minmax(min(100%,420px),1fr));gap:18px}
article{padding:20px;background:white;border-radius:14px}video{width:100%;border-radius:6px}
small{color:#546177}h3{margin:0 0 12px}b{font-size:14px;color:#457363;float:right}
</style>
<header>ZIPZI　/　混合建模　·　16 组对照</header><h1>从发根到发梢</h1>
<p>先看每组对照，再用本分支新版 Editor 打开工程。视频按重开后的顶点绘制，0.5 倍速。请按编号、版本和帧号记录意见。</p>
<a href="fish-regression/大肥鱼-单链.zipzi">大肥鱼单链工程 ↗</a>
<a href="fish-regression/peaks.csv">原件峰值数据</a>
<a href="docs/plans/fish-rig-regression.md">回归说明</a>
<a href="docs/plans/warp-skinning-examples.md">逐项验收</a>
<a href="docs/plans/surface-anchor-review.md">锚点设置</a><nav>"""


def links(files):
    return "".join(
        f'<a href="{escape(p.relative_to(ROOT).as_posix())}">{escape(p.stem)}</a>'
        for p in files
    )


def index():
    guide = (PLANS / "warp-skinning-examples.md").read_text()
    titles = dict(re.findall(r"^### (\w\d) (.+)$", guide, re.M))
    titles.update(A1="Warp 表面锚定", A2="Rotation 表面锚定")
    page = PAGE + "".join(f'<a href="#{k}">{v[0]}</a>' for k, v in GROUPS.items()) + "</nav>"
    for folder, (group, cases) in GROUPS.items():
        page += f'<h2 id="{folder}">{group}　<a href="{folder}/overview.mp4">完整标注版 ↗</a></h2><main>'
        for case in cases.split():
            path = ROOT / folder / case
            projects = sorted(path.glob("*.zipzi"))
            movies = sorted(path.glob("*-clean.mp4"))
            frames = sorted(path.glob("*.png"))
            if not (projects and movies and frames):
                raise ValueError(f"Incomplete case {path}")
            page += f'<article><b>待审阅</b><h3>{case}　{escape(titles[case])}</h3>'
            for movie in movies:
                stem = movie.name.removesuffix("-clean.mp4")
                poster = sorted(path.glob(f"{stem}-*.png"))[1]
                page += f'<video preload="none" controls poster="{poster.relative_to(ROOT)}" src="{movie.relative_to(ROOT)}"></video>'
            page += f'<p>{links(projects)}</p><small>{links(frames)}{links(sorted(path.glob("*.csv")))}</small></article>'
        page += "</main>"
    return page


def main():
    page = index()
    with ZipFile(ROOT / "zipzi-warp-review.zip", "x", ZIP_DEFLATED) as archive:
        archive.writestr("index.html", page)
        for folder in GROUPS:
            for path in sorted((ROOT / folder).rglob("*")):
                if path.is_file() and "cache" not in path.parts and not path.name.startswith("."):
                    archive.write(path, path.relative_to(ROOT))
        for guide in GUIDES:
            # Keep the review bundle's public paths independent of the repository archive.
            archive.write(PLANS / (guide + ".md"), f"docs/plans/{guide}.md")
        for name in ("大肥鱼-单链.zipzi", "peaks.csv"):
            path = ROOT / "fish-regression" / name
            archive.write(path, path.relative_to(ROOT))


if __name__ == "__main__":
    main()
