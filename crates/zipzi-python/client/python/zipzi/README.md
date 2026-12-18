# Zipzi Python SDK

| Start with a character | First check |
| --- | --- |
| [Open an existing project](docs/getting-started.md#inspect-an-existing-project) | [Inventory](docs/guide.md#inventory-an-unfamiliar-project) motions, controls, bones and slots |
| [Find or rebuild a blink](docs/animation.md#find-a-blink) | Check slot switches, image tracks and the resolved skin |
| [Animate images on a mesh](docs/frame-animation.md) | Create a 12 FPS loop, edit a blink and drive it from a parameter |
| [Turn a head and delay the hair](docs/functions.md) | Compare a direct local key with a shared weight |
| [Ease a parameter track](docs/functions.md#ease-a-parameter-track) | Keep the authored peaks and shape the intervals with a preset or Bézier handles |
| [Reuse part of a motion](docs/functions.md#retime-one-occurrence) | Apply chosen presets and inspect both clocks |
| [A control moves but the picture stays still](docs/diagnostics.md) | Check the exact source, local time and weight |
| [Change one saved key](docs/diagnostics.md#change-a-saved-key) | Resolve stable IDs and compare a candidate before publishing |

- [Installation and first scripts](docs/getting-started.md) for Local and Connected sessions.
- [Workflow guide](docs/guide.md) and [lifetimes and recovery](docs/lifecycle.md) for querying, editing, saving and handling timeouts.
- [Rigging](docs/rig.md), [skinning](docs/skinning.md), [animation](docs/animation.md) and [runnable recipes](docs/recipes.py).
- [Generated API reference](docs/reference/index.md) for methods, value types and result shapes.

Inspect the installed API offline with `zipzi.describe("Session.query").format()`. Use `importlib.resources.files("zipzi")` to locate the bundled guides.
