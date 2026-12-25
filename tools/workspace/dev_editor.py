"""Editor development build, publication and watcher; platform lifecycle is shared."""
import argparse
import importlib.util
from contextlib import contextmanager
import json
import os
from pathlib import Path
import plistlib
import shutil
import subprocess
import sys
import threading
import time
import uuid

from dev_lifecycle import Lifecycle, save
from dev_platform import file_lock, executable_name
from dev_process import matching
from workspace_tools import executable

ROOT = Path(__file__).resolve().parents[2]


class Editor:
    def __init__(self, root=ROOT):
        self.root = Path(root).resolve()
        self.state = self.root / 'target/dev-editor'
        self.lifecycle = Lifecycle(self.state)
        self.bundle = self.root / 'target/Zipzi Editor Dev.app'
        self.binary = (self.bundle / 'Contents/MacOS/zipzi-editor' if sys.platform == 'darwin'
                       else self.state / executable_name('zipzi-editor'))
        self.env = dict(os.environ, ZIPZI_DEV_BACKGROUND='1',
                        ZIPZI_DEV_CONTROL_DIR=str(self.state),
                        ZIPZI_DEV_SESSION_DIR=str(self.root / 'target/dev-session-zipzi-editor'),
                        ZIPZI_EDITOR_HOST=str(self.binary))
        # Metal also draws a compact counter on popup layers.
        if sys.platform == 'darwin':
            self.env.setdefault('MTL_HUD_ENABLED', '1')
        if self.env.get('MTL_HUD_ENABLED') == '1':
            self.env.setdefault('MTL_HUD_ALIGNMENT', 'bottomleft')
            self.env.setdefault('MTL_HUD_SCALE', '0.16')

    def build(self):
        # Separate from tests. An explicit dev override is caller-relative.
        target = Path(os.environ.get('ZIPZI_DEV_TARGET_DIR', str(self.root / 'target/dev'))).resolve()
        command = ['cargo', 'build', '--locked', '-p', 'zipzi-editor', '--target-dir', str(target),
                   '--message-format=json-render-diagnostics']
        with (self.state / 'build.jsonl').open('w', encoding='utf-8') as output, (self.state / 'build.log').open('w', encoding='utf-8') as errors:
            result = subprocess.run(command, cwd=self.root, env=self.env, stdout=output, stderr=errors)
        if result.returncode:
            print((self.state / 'build.log').read_text(encoding='utf-8', errors='replace')[-8000:], file=sys.stderr)
            raise subprocess.CalledProcessError(result.returncode, command)
        return [str(executable((self.state / 'build.jsonl').read_text(encoding='utf-8'), 'zipzi-editor'))]

    def guard(self, owned):
        untracked = [item for item in matching(self.binary) if item not in owned]
        if untracked:
            raise RuntimeError(f'Untracked development instances: {[item.pid for item in untracked]}; close them before reload')

    def publish(self, command):
        self.binary.parent.mkdir(parents=True, exist_ok=True)
        temporary = self.binary.with_name(self.binary.name + '.' + uuid.uuid4().hex)
        try:
            shutil.copy2(command[0], temporary)
            os.replace(temporary, self.binary)
        finally:
            temporary.unlink(missing_ok=True)
        if sys.platform == 'darwin':
            resources = self.bundle / 'Contents/Resources'
            resources.mkdir(parents=True, exist_ok=True)
            shutil.copy2(self.root / 'LICENSE-GPL-3.0', resources / 'LICENSE')
            icon = self.root / 'crates/zipzi-editor/assets/app-icons/zipzi-editor-icon-vector.icns'
            if icon.exists():
                shutil.copy2(icon, resources / 'AppIcon.icns')
            catalog = self.root / 'crates/zipzi-editor/assets/app-icons/Assets.car'
            if catalog.exists():
                shutil.copy2(catalog, resources / 'Assets.car')
            spec = importlib.util.spec_from_file_location('zipzi_release', ROOT / 'tools/packaging/release.py')
            release = importlib.util.module_from_spec(spec)
            spec.loader.exec_module(release)
            with (self.bundle / 'Contents/Info.plist').open('wb') as stream:
                plistlib.dump(dict(CFBundleIdentifier='dev.zipzi.editor.watch', CFBundleName='Zipzi Editor Dev',
                    CFBundleExecutable='zipzi-editor', CFBundlePackageType='APPL', CFBundleVersion='0.1.0',
                    CFBundleIconFile='AppIcon', NSHighResolutionCapable=True,
                    **({'CFBundleIconName': 'ZipziEditor'} if catalog.exists() else {}),
                    **release.project_document_types(development=True)), stream)
        elif sys.platform == 'win32':
            # The executable embeds UI assets, its icon and the GPUI DPI manifest.
            # Keep the applicable licenses beside the development portable binary.
            for name in ('LICENSE-GPL-3.0', 'LICENSE-MIT', 'LICENSING.md', 'THIRD_PARTY_NOTICES.md'):
                shutil.copy2(self.root / name, self.binary.parent / name)
        return [str(self.binary)]

    def request_stop(self, owned):
        if sys.platform != 'win32':
            return
        for identity in owned:
            if identity.process() is None:
                continue
            request = self.state / f'quit-{identity.pid}.json'
            response = self.state / f'quit-{identity.pid}.reply.json'
            nonce = uuid.uuid4().hex
            save(request, {'nonce': nonce})
            deadline = time.monotonic() + 15
            try:
                while identity.process() is not None:
                    try:
                        result = json.loads(response.read_text(encoding='utf-8'))
                    except (FileNotFoundError, json.JSONDecodeError):
                        result = {}
                    if result.get('nonce') == nonce and result.get('error'):
                        raise RuntimeError(result['error'])
                    if time.monotonic() >= deadline:
                        raise TimeoutError('Editor did not confirm a safe exit; the running process was preserved')
                    time.sleep(.05)
            finally:
                request.unlink(missing_ok=True)
                response.unlink(missing_ok=True)

    def reload(self):
        result = self.lifecycle.reload(self.build, cwd=self.root, env=self.env,
            timeout=float(os.environ.get('ZIPZI_DEV_START_TIMEOUT', '15')),
            publish=self.publish, guard=self.guard, before_stop=self.request_stop)
        print(f"Resident host {result['reused']} reused" if 'reused' in result else f"Editor ready: {result['owned'].pid}")
        return result

    @contextmanager
    def watch_events(self):
        watcher_path = shutil.which('watchexec')
        if watcher_path is None:
            raise RuntimeError('watchexec is required for editor watch; install it with: cargo install --locked watchexec-cli')
        command = [watcher_path, '--only-emit-events', '--project-origin', str(self.root),
                   '--exts', 'rs,toml,lock,metal,wgsl,svg,icns,ico,rc,manifest,py',
                   '--watch-non-recursive', str(self.root)]
        for directory in ('crates', 'vendor', 'tools'):
            command += ['--watch', str(self.root / directory)]
        options = {'creationflags': subprocess.CREATE_NO_WINDOW} if os.name == 'nt' else {'start_new_session': True}
        watcher = subprocess.Popen(command, cwd=self.root, stdin=subprocess.DEVNULL,
                                   stdout=subprocess.PIPE, text=True, encoding='utf-8', **options)
        changed = threading.Event()
        def receive():
            try:
                for line in watcher.stdout:
                    if any(tag['kind'] == 'path' for tag in json.loads(line).get('tags', [])):
                        changed.set()
            finally:
                changed.set()  # Wake the monitor if the watcher exits.
        reader = threading.Thread(target=receive, daemon=True, name='dev-file-events')
        reader.start()
        try:
            yield watcher, changed
        finally:
            if watcher.poll() is None:
                watcher.terminate()
            try:
                watcher.wait(timeout=5)
            except subprocess.TimeoutExpired:
                watcher.kill()
                watcher.wait()
            reader.join()
            watcher.stdout.close()

    def watch(self):
        with file_lock(self.state / 'watch.lock', blocking=False), self.watch_events() as (watcher, changed):
            print('Watching source changes with watchexec')
            result = self.reload()
            if 'reused' in result:
                return 0
            while self.lifecycle.active():
                pending = changed.wait(.5)
                if watcher.poll() is not None:
                    raise RuntimeError(f'watchexec exited with status {watcher.returncode}; file watching stopped')
                if pending:
                    # Clear before building: edits received during the build
                    # remain queued for one more reload.
                    changed.clear()
                    try:
                        result = self.reload()
                        if 'reused' in result:
                            return 0
                    except BlockingIOError:
                        # Another reload is in progress; retry this change next tick.
                        time.sleep(.5)
                        changed.set()
                    except (subprocess.CalledProcessError, RuntimeError, TimeoutError) as error:
                        print(error, file=sys.stderr)
            print('Editor closed; stopping watcher')
        return 0


def main(args=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('mode', nargs='?', default='watch', choices=('watch', 'reload', 'run', 'stop'))
    mode = parser.parse_args(args).mode
    editor = Editor()
    if mode == 'stop':
        editor.lifecycle.stop(before_stop=editor.request_stop)
        return 0
    if mode == 'watch':
        return editor.watch()
    result = editor.reload()
    if mode == 'run' and 'owned' in result:
        process = result['owned'].process()
        return process.wait() if process else 0
    return 0
