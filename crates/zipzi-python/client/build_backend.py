"""uv_build backend with POSIX PAX source distributions for PyPI."""
import gzip
from pathlib import Path
import tarfile
import tempfile
import uv_build


def __getattr__(name):
    return getattr(uv_build, name)


def build_sdist(sdist_directory, config_settings=None):
    filename = uv_build.build_sdist(sdist_directory, config_settings)
    destination = Path(sdist_directory) / filename
    # uv_build 0.10.7 emits GNU tar headers. Keep its source selection and
    # metadata, changing only the archive encoding to POSIX PAX.
    with tempfile.TemporaryDirectory(dir=destination.parent) as folder:
        staged = Path(folder) / filename
        with tarfile.open(destination, 'r:gz') as source, staged.open('wb') as stream:
            with gzip.GzipFile(filename='', mode='wb', fileobj=stream, mtime=0) as compressed:
                with tarfile.open(fileobj=compressed, mode='w', format=tarfile.PAX_FORMAT) as archive:
                    for member in source:
                        archive.addfile(member, source.extractfile(member) if member.isfile() else None)
        staged.replace(destination)
    return filename
